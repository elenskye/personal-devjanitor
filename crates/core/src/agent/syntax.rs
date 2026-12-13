//! Checks a proposed PowerShell line before it becomes a card, with PowerShell's own parser: the line is
//! parsed, never run. Caught: syntax errors (a quote left open), an unquoted name or path with a space
//! (`-Name Creative Cloud`, `C:\Program Files\x`: an argument no parameter takes), unknown parameters,
//! cmd switches on aliases (`del /s`), commands this computer doesn't have (unless the line defines them or
//! asks `Get-Command` first).

use super::proc::{self, Limits};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// The check itself may not hold a turn up.
const TIMEOUT: Duration = Duration::from_secs(10);
const MARK: &str = "##check##";

/// One problem per line, then [`MARK`] (without it the check itself failed, which says nothing about the
/// line). `$c` holds the line.
const SCRIPT: &str = r#"
$e=$null;$t=$null
$ast=[System.Management.Automation.Language.Parser]::ParseInput($c,[ref]$t,[ref]$e)
if($e){ $e | Select-Object -First 3 | ForEach-Object { 'syntax: '+$_.Message } }
else {
 $own=@($ast.FindAll({$args[0] -is [System.Management.Automation.Language.FunctionDefinitionAst]},$true)|ForEach-Object{$_.Name})
 foreach($x in $ast.FindAll({$args[0] -is [System.Management.Automation.Language.CommandAst]},$true)){
  $n=$x.GetCommandName(); if(!$n){continue}
  if($n -match '^(Set-Alias|New-Alias|sal|nal|Get-Command|gcm)$'){ $own+=@($x.CommandElements|Select-Object -Skip 1|ForEach-Object{$_.Extent.Text.Trim('"',"'")}) }
  if($own -contains $n){continue}
  $g=Get-Command $n -ErrorAction SilentlyContinue | Select-Object -First 1
  if(!$g){ 'missing: '+$n; continue }
  if($g.CommandType -eq 'Alias'){$g=Get-Command $g.Definition -ErrorAction SilentlyContinue | Select-Object -First 1}
  if(!$g){continue}
  if($g.CommandType -ne 'Cmdlet' -and $g.CommandType -ne 'Function'){continue}
  try{$b=[System.Management.Automation.Language.StaticParameterBinder]::BindCommand($x,$true)}catch{continue}
  foreach($k in $b.BindingExceptions.Keys){ 'argument: '+$n+': '+$b.BindingExceptions[$k].BindingException.Message }
 }
}
'##check##'
"#;

/// `Err`: why the line won't run, for the model. A check that can't be made passes.
pub fn check(command: &str, stop: &AtomicBool) -> Result<(), String> {
    if !cfg!(windows) {
        return Ok(());
    }
    let script = format!(
        "$c=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{}'))\n{SCRIPT}",
        proc::base64(command.as_bytes())
    );
    let mut raw = Vec::new();
    let limits = Limits { total: Some(TIMEOUT), ..Default::default() };
    let ran = proc::run(proc::powershell(&script), limits, stop, &mut |b| raw.extend_from_slice(b));
    if ran.is_err() {
        return Ok(());
    }
    verdict(&proc::text(&raw))
}

fn verdict(out: &str) -> Result<(), String> {
    let Some((found, _)) = out.split_once(MARK) else { return Ok(()) };
    let problems: Vec<&str> = found.lines().map(str::trim).filter(|l| !l.is_empty()).take(4).collect();
    if problems.is_empty() {
        return Ok(());
    }
    Err(format!(
        "这条命令在 PowerShell 里跑不了，没出卡片：{}。改对了再提一次：带空格的名字和路径加引号，删文件夹用 \
         cmd /c rd /s /q \"…\"，删文件用 Remove-Item -LiteralPath \"…\"。",
        problems.join("；")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdicts() {
        assert!(verdict("").is_ok() && verdict("half an answer").is_ok(), "no verdict, no refusal");
        assert!(verdict("\r\n##check##\r\n").is_ok());
        let e = verdict("missing: docker\r\n##check##\r\n").unwrap_err();
        assert!(e.contains("missing: docker"));
    }

    #[cfg(windows)]
    #[test]
    fn powershell_says_what_is_wrong() {
        let no = AtomicBool::new(false);
        for bad in [
            "Stop-Process -Name CCXProcess,Creative Cloud,CoreSync -Force",
            r"Remove-Item C:\Program Files\Adobe -Recurse -Force",
            "Remove-Item \"C:\\x -Recurse",
            r"del /s /q C:\x",
            "Remove-Item C:\\x -Rekurse",
            "no-such-command-here --all",
        ] {
            assert!(check(bad, &no).is_err(), "{bad}");
        }
        for good in [
            "Stop-Process -Name 'CCXProcess','Creative Cloud' -Force -ErrorAction SilentlyContinue",
            "Remove-Item -LiteralPath \"C:\\Program Files\\名字\" -Recurse -Force",
            r"Get-ChildItem C:\x | Where-Object { $_.Length -gt 1 } | Remove-Item -Force",
            "dism /online /Cleanup-Image /StartComponentCleanup",
            r#"cmd /c rd /s /q "C:\a b"; if (Test-Path -LiteralPath "C:\a b") { throw "没删干净" }"#,
            "if (Get-Command zz-none -ErrorAction SilentlyContinue) { zz-none --purge }",
            "Set-Alias zz Get-Item; zz C:\\",
            "Stop-Service wuauserv -Force; Remove-Item 'C:\\x' -Recurse; Start-Service wuauserv",
        ] {
            assert_eq!(check(good, &no), Ok(()), "{good}");
        }
    }
}
