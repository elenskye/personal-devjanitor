//! SLIM: Windows' component store (`WinSxS`) without the versions newer updates replaced. DISM does it, in the
//! elevated helper; never with `/ResetBase` (installed updates can still be uninstalled) and never as part of
//! one-click cleaning. Stopping it is safe: Windows goes on where it was the next time.

use crate::agent::proc::{Killed, Outcome};

/// The PowerShell line the helper runs. DISM's own exit code comes back.
pub const SCRIPT: &str = r#"& "$env:SystemRoot\System32\Dism.exe" /Online /English /Cleanup-Image /StartComponentCleanup; exit $LASTEXITCODE"#;

/// DISM's output as it comes: the last percentage it printed, and its last lines for an error.
#[derive(Debug, Default)]
pub struct Output {
    text: String,
    percent: Option<f64>,
}

impl Output {
    /// Takes the next bytes; the new percentage when it changed.
    pub fn push(&mut self, bytes: &[u8]) -> Option<f64> {
        self.text.push_str(&String::from_utf8_lossy(bytes));
        // a number may be cut in two: everything but the last unfinished line is looked at once only
        let now = self.text.rmatch_indices('%').find_map(|(i, _)| {
            let s = &self.text[..i];
            let at = s.rfind(|c: char| !c.is_ascii_digit() && c != '.').map_or(0, |p| p + 1);
            s[at..].parse::<f64>().ok().filter(|p| (0.0..=100.0).contains(p))
        });
        if self.text.len() > 8192 {
            let mut cut = self.text.len() - 4096;
            while !self.text.is_char_boundary(cut) {
                cut += 1;
            }
            self.text.drain(..cut);
        }
        let new = now.filter(|_| now != self.percent)?;
        self.percent = Some(new);
        Some(new)
    }

    /// Why it failed, in words for the page.
    fn why(&self, code: i32) -> String {
        match code as u32 {
            0x800F_0806 => "Windows 还有更新没装完，重启以后再来".into(),
            740 | 5 => "没有管理员权限".into(),
            _ => {
                let said = self.text.lines().map(str::trim).rfind(|l| {
                    !l.is_empty() && !l.starts_with('[') && !l.contains("dism.log") && !l.contains("DISM.log")
                });
                match said {
                    Some(l) => format!("DISM 退出码 {code:#x}：{l}"),
                    None => format!("DISM 退出码 {code:#x}"),
                }
            }
        }
    }

    /// What the run came to: `Ok(stopped)`, or why it failed.
    pub fn end(&self, o: Outcome) -> Result<bool, String> {
        match (o.killed, o.code) {
            (Some(Killed::Stopped), _) => Ok(true),
            (Some(_), _) => Err("DISM 15 分钟没动静，没再等它".into()),
            // 3010: done, the rest goes at the next restart
            (None, Some(0 | 3010)) => Ok(false),
            (None, Some(c)) => Err(self.why(c)),
            (None, None) => Err("DISM 中途没了".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_dism_progress() {
        let mut o = Output::default();
        assert_eq!(
            o.push(b"\r\nDeployment Image Servicing and Management tool\r\nVersion: 10.0.26100.1\r\n\r\n"),
            None
        );
        assert_eq!(o.push(b"[==   "), None);
        assert_eq!(o.push(b"  4.5%   "), Some(4.5));
        assert_eq!(o.push(b"      ]\r\n"), None);
        assert_eq!(o.push(b"[=====20.0%    ] \r\n[======= 35.1%"), Some(35.1));
        assert_eq!(o.push(b"[==========================100.0%==========================] \r\n"), Some(100.0));
        for _ in 0..500 {
            o.push("[==== 99.9% ====] 完\r\n".as_bytes());
        }
        assert!(o.text.len() <= 8192 + 64);
    }

    #[test]
    fn ends() {
        let end = |code, killed| Outcome { code, killed };
        let mut o = Output::default();
        o.push(b"[== 10.0% ]\r\nError: 87\r\n\r\nThe cleanup-image option is unknown.\r\nThe DISM log file can be found at C:\\Windows\\Logs\\DISM\\dism.log\r\n");
        assert_eq!(o.end(end(Some(0), None)), Ok(false));
        assert_eq!(o.end(end(Some(3010), None)), Ok(false));
        assert_eq!(o.end(end(None, Some(Killed::Stopped))), Ok(true));
        assert_eq!(o.end(end(Some(87), None)).unwrap_err(), "DISM 退出码 0x57：The cleanup-image option is unknown.");
        assert!(o.end(end(Some(0x800F_0806_u32 as i32), None)).unwrap_err().contains("重启"));
        assert!(o.end(end(None, Some(Killed::Idle))).is_err() && o.end(end(None, None)).is_err());
        assert!(SCRIPT.contains("/StartComponentCleanup") && !SCRIPT.to_lowercase().contains("resetbase"));
    }
}
