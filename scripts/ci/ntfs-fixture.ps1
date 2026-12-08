# NTFS fixture volume for CI's scan check (Windows runner, admin, pwsh 7).
#
#   ./ntfs-fixture.ps1 -Vhd <file.vhd>            create, attach, format, fill; last output line = "X:"
#   ./ntfs-fixture.ps1 -Vhd <file.vhd> -Detach    detach and delete it (safe to run if it never got made)
#
# A 32 MiB VHD formatted NTFS ("DJFIX"), filled with the cases the MFT reader must get right. The
# script is ASCII on purpose: Unicode names are built from code points.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Vhd,
    [switch] $Detach
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Invoke-DiskPart([string[]] $Lines) {
    $file = Join-Path ([IO.Path]::GetTempPath()) "djfix-diskpart-$PID.txt"
    Set-Content -LiteralPath $file -Value $Lines -Encoding ascii
    try {
        & diskpart /s $file 2>&1 | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "diskpart failed ($LASTEXITCODE)" }
    } finally {
        Remove-Item -LiteralPath $file -ErrorAction SilentlyContinue
    }
}

function Invoke-Tool([string] $Exe, [string[]] $ToolArgs) {
    & $Exe @ToolArgs 2>&1 | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "$Exe $ToolArgs failed ($LASTEXITCODE)" }
}

function New-Dir([string] $Path) {
    New-Item -ItemType Directory -Force -Path $Path | Out-Null
}

# $Count copies of one byte (1..255): every 4 KiB block of it is one repeated byte, which the image
# format stores in a byte.
function Get-Bytes([long] $Count, [int] $Fill) {
    $bytes = [byte[]]::new($Count)
    [Array]::Fill($bytes, [byte]$Fill)
    return , $bytes
}

function New-Data([string] $Path, [long] $Size, [int] $Fill) {
    New-Dir (Split-Path -Parent $Path)
    [IO.File]::WriteAllBytes($Path, (Get-Bytes $Size $Fill))
}

if ($Detach) {
    if (Test-Path -LiteralPath $Vhd) {
        Invoke-DiskPart @("select vdisk file=`"$Vhd`"", 'detach vdisk')
        Remove-Item -LiteralPath $Vhd
    }
    return
}

$taken = [IO.DriveInfo]::GetDrives() | ForEach-Object { $_.Name.Substring(0, 1).ToUpperInvariant() }
$letter = [char[]]'ZYXWVUTSRQPONMLKJIHGFE' | ForEach-Object { [string]$_ } |
    Where-Object { $taken -notcontains $_ } | Select-Object -First 1
if (-not $letter) { throw 'no free drive letter' }

Invoke-DiskPart @(
    "create vdisk file=`"$Vhd`" maximum=32 type=expandable",
    "select vdisk file=`"$Vhd`"",
    'attach vdisk',
    'convert mbr',
    'create partition primary',
    'format fs=ntfs unit=4096 quick label=DJFIX',
    "assign letter=$letter"
)
$R = "${letter}:"
for ($i = 0; -not (Test-Path -LiteralPath "$R\"); $i++) {
    if ($i -ge 60) { throw "$R did not appear" }
    Start-Sleep -Milliseconds 500
}

# Nested folders; files of many sizes: empty, resident, exactly one cluster, one byte more, > 1 MiB.
New-Dir "$R\nested\a\b\c\d\e"
New-Dir "$R\empty"
$fill = 1
foreach ($size in 0, 1, 100, 700, 1023, 4096, 4097, 65536, 1048579) {
    New-Data "$R\nested\size-$size.bin" $size $fill
    $fill++
}
New-Data "$R\nested\a\b\c\d\e\leaf.bin" 12345 50

# Names: 200 characters, Chinese, an emoji (a UTF-16 surrogate pair), mixed case.
$long = ('L' * 196) + '.txt'
New-Data "$R\names\$long" 3000 60
$zh = -join @([char]0x4E2D, [char]0x6587)
$emoji = [char]::ConvertFromUtf32(0x1F600)
New-Data "$R\names\$zh\$zh-$emoji.txt" 5000 61
New-Data "$R\names\MixedCase.TXT" 10 62

# Alternate data streams: a resident one, and a non-resident one (40 KB). A directory listing reports
# the unnamed stream only, so ci.yml allows the difference in ads\nonresident.
New-Data "$R\ads\resident\note.txt" 50 70
Set-Content -LiteralPath "$R\ads\resident\note.txt" -Stream 'note' -Value 'hello'
New-Data "$R\ads\nonresident\payload.bin" 2000 71
$ads = Get-Bytes 40000 72
Set-Content -LiteralPath "$R\ads\nonresident\payload.bin" -Stream 'payload' -Value $ads -AsByteStream

# Hard links: a pair across folders, and one file with 200 names (its $FILE_NAMEs overflow the
# record: attribute list + extension records). That attribute list is non-resident (8 KiB), which
# the MFT counts and a directory listing can't see: ci.yml allows the difference in links\many.
New-Data "$R\links\a\pair.bin" 20000 80
New-Dir "$R\links\b"
New-Item -ItemType HardLink -Path "$R\links\b\pair.bin" -Target "$R\links\a\pair.bin" | Out-Null
New-Data "$R\links\many\0.bin" 9000 81
for ($k = 1; $k -lt 200; $k++) {
    New-Item -ItemType HardLink -Path "$R\links\many\$k.bin" -Target "$R\links\many\0.bin" | Out-Null
}

# Compressed folder: the folder flag makes new files compressed; the second compact makes sure.
New-Dir "$R\compressed"
Invoke-Tool compact @('/c', '/q', "$R\compressed")
New-Data "$R\compressed\text.txt" 560000 68
New-Data "$R\compressed\random.bin" 100000 90
Invoke-Tool compact @('/c', '/q', '/i', "$R\compressed\*")

# Sparse: 4 MiB written, then everything but [1 MiB, 1 MiB + 64 KiB) deallocated.
$sparse = "$R\sparse\sparse.bin"
New-Data $sparse 4194304 100
Invoke-Tool fsutil @('sparse', 'setflag', $sparse)
Invoke-Tool fsutil @('sparse', 'setrange', $sparse, '0', '1048576')
Invoke-Tool fsutil @('sparse', 'setrange', $sparse, '1114112', '3080192')

# WOF-compressed (compact /exe, as CompactOS): the unnamed stream goes sparse and empty, the data moves
# to the named stream WofCompressedData (~20 KB here: non-resident). 256 KiB of a 251-byte pattern.
$wof = "$R\wof\packed.bin"
$pattern = [byte[]]::new(262144)
for ($k = 0; $k -lt $pattern.Length; $k++) { $pattern[$k] = [byte](($k * 7) % 251) }
New-Dir "$R\wof"
[IO.File]::WriteAllBytes($wof, $pattern)
# Best effort: compact /exe refuses this VHD on the runner ([ERR], exit 1); then the file stays plain and
# WOF is covered by the C: check only.
& compact /c /q /exe:xpress4k $wof 2>&1 | Out-Host
if ($LASTEXITCODE -ne 0) {
    Write-Warning "WOF compression unavailable on the fixture volume ($LASTEXITCODE)"
    $global:LASTEXITCODE = 0 # the runner fails the step on a non-zero exit code left behind
}

# Reparse points (listed, never followed): a junction and a directory symlink, both on this volume.
New-Dir "$R\reparse"
New-Item -ItemType Junction -Path "$R\reparse\junction" -Target "$R\nested" | Out-Null
New-Item -ItemType SymbolicLink -Path "$R\reparse\dirlink" -Target "$R\nested\a" | Out-Null

# A folder index over several index blocks: 300 small (resident) files of 1..40 bytes.
New-Dir "$R\many"
for ($k = 0; $k -lt 300; $k++) {
    New-Data ("$R\many\file-{0:D4}.txt" -f $k) ($k % 40 + 1) 120
}

# Flush so the raw volume (read through \\.\X:) has everything on it.
try { Write-VolumeCache -DriveLetter $letter } catch { Write-Warning "Write-VolumeCache: $_" }
Write-Output $R
