//! A live NTFS volume (`\\.\C:`) as [`ReadAt`](crate::scan::ReadAt). Needs admin. Windows only.
//!
//! A raw volume handle only accepts reads whose offset and length are multiples of the sector
//! size. Aligned requests go straight into the caller's buffer; anything else goes through an
//! aligned bounce buffer, so callers (the image encoder, tests) may read any range.

use crate::error::{Error, Result};
use crate::scan::ReadAt;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, SetFilePointerEx, FILE_BEGIN, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::Ioctl::{
    DISK_GEOMETRY, FSCTL_ALLOW_EXTENDED_DASD_IO, GET_LENGTH_INFORMATION, IOCTL_DISK_GET_DRIVE_GEOMETRY,
    IOCTL_DISK_GET_LENGTH_INFO,
};
use windows::Win32::System::IO::DeviceIoControl;

/// Bounce reads are done in pieces of at most this many bytes.
const BOUNCE: usize = 1 << 20;

pub struct Volume {
    handle: HANDLE,
    path: String,
    len: u64,
    /// Logical sector size: the alignment every read needs.
    sector: u64,
    bounce: Vec<u8>,
}

/// Opens drive `letter` (`'C'`) for raw reading.
pub fn open(letter: char) -> Result<Volume> {
    if !letter.is_ascii_alphabetic() {
        return Err(Error::Refused(format!("not a drive letter: {letter:?}")));
    }
    let path = format!(r"\\.\{}:", letter.to_ascii_uppercase());
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    // SAFETY: `wide` is NUL-terminated and outlives the call; no security attributes or template.
    // Sharing read + write is required for a volume that is mounted and in use.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .map_err(|e| Error::io(&path, e.into()))?;
    // From here on `Drop` closes the handle, whatever fails next.
    let mut vol = Volume { handle, path, len: 0, sector: 4096, bounce: Vec::new() };

    // The file system hides the volume's last sector(s) (NTFS keeps its backup boot sector there): a
    // read reaching them ends early unless the handle may read the whole partition. Best effort: the
    // $MFT never lives there, only a whole-volume image needs it.
    let mut got = 0u32;
    // SAFETY: no buffers; `got` outlives the synchronous call.
    let _ = unsafe {
        DeviceIoControl(vol.handle, FSCTL_ALLOW_EXTENDED_DASD_IO, None, 0, None, 0, Some(&raw mut got), None)
    };

    let mut info = GET_LENGTH_INFORMATION::default();
    vol.ioctl(IOCTL_DISK_GET_LENGTH_INFO, &mut info).map_err(|e| Error::io(&vol.path, e))?;
    vol.len = u64::try_from(info.Length).unwrap_or(0);

    let mut geo = DISK_GEOMETRY::default();
    // Unknown sector size: 4096 is a multiple of every sector size Windows supports.
    if vol.ioctl(IOCTL_DISK_GET_DRIVE_GEOMETRY, &mut geo).is_ok()
        && geo.BytesPerSector.is_power_of_two()
        && (512..=4096).contains(&geo.BytesPerSector)
    {
        vol.sector = u64::from(geo.BytesPerSector);
    }
    Ok(vol)
}

impl Volume {
    /// Volume size in bytes.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn sector_size(&self) -> u64 {
        self.sector
    }

    /// An output-only control code filling `out`.
    fn ioctl<T>(&self, code: u32, out: &mut T) -> std::io::Result<()> {
        let mut got = 0u32;
        // SAFETY: `out` is a live, exclusively borrowed `T` of the size passed; `got` outlives the
        // synchronous call; no input buffer, no OVERLAPPED.
        unsafe {
            DeviceIoControl(
                self.handle,
                code,
                None,
                0,
                Some((out as *mut T).cast()),
                std::mem::size_of::<T>() as u32,
                Some(&raw mut got),
                None,
            )
        }
        .map_err(std::io::Error::from)
    }

    /// Reads exactly `buf.len()` bytes at `offset`; both must be sector aligned.
    fn read_aligned(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        let pos = i64::try_from(offset).map_err(|_| std::io::ErrorKind::InvalidInput)?;
        // SAFETY: plain call on our open handle; no out-pointer.
        unsafe { SetFilePointerEx(self.handle, pos, None, FILE_BEGIN) }.map_err(std::io::Error::from)?;
        let mut done = 0;
        while done < buf.len() {
            // ReadFile takes a u32 length; stay sector aligned below 4 GiB
            let n = (buf.len() - done).min(1 << 30);
            let mut got = 0u32;
            // SAFETY: the slice is valid for writes of its length; `got` outlives the synchronous call.
            unsafe { ReadFile(self.handle, Some(&mut buf[done..done + n]), Some(&raw mut got), None) }
                .map_err(std::io::Error::from)?;
            if got == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            done += got as usize;
        }
        Ok(())
    }
}

impl ReadAt for Volume {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        let s = self.sector;
        if offset.is_multiple_of(s) && (buf.len() as u64).is_multiple_of(s) {
            return self.read_aligned(offset, buf);
        }
        // Unaligned: read the covering sectors piecewise into the bounce buffer, copy out.
        let mut bounce = std::mem::take(&mut self.bounce);
        bounce.resize(BOUNCE.max(s as usize), 0);
        let mut done = 0usize;
        let mut result = Ok(());
        while done < buf.len() {
            let at = offset + done as u64;
            let start = at - at % s;
            let skip = (at - start) as usize;
            let want = (buf.len() - done).min(bounce.len() - skip);
            let span = ((skip + want) as u64).div_ceil(s) * s;
            if let Err(e) = self.read_aligned(start, &mut bounce[..span as usize]) {
                result = Err(e);
                break;
            }
            buf[done..done + want].copy_from_slice(&bounce[skip..skip + want]);
            done += want;
        }
        self.bounce = bounce;
        result
    }
}

impl Drop for Volume {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateFileW and is closed exactly once, here.
        let _ = unsafe { CloseHandle(self.handle) };
    }
}
