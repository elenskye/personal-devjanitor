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

# A file of $Size pseudo-random bytes (seeded: the same content every run).
function New-Data([string] $Path, [long] $Size, [int] $Seed) {
    New-Dir (Split-Path -Parent $Path)
    $bytes = [byte[]]::new($Size)
    [Random]::new($Seed).NextBytes($bytes)
    [IO.File]::WriteAllBytes($Path, $bytes)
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
$seed = 1
foreach ($size in 0, 1, 100, 700, 1023, 4096, 4097, 65536, 1048579) {
    New-Data "$R\nested\size-$size.bin" $size $seed
    $seed++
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
$ads = [byte[]]::new(40000)
[Random]::new(72).NextBytes($ads)
Set-Content -LiteralPath "$R\ads\nonresident\payload.bin" -Stream 'payload' -Value $ads -AsByteStream

# Hard links: a pair across folders, and one file with 200 names (its $FILE_NAMEs overflow the
# record: attribute list + extension records).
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
$text = [Text.Encoding]::ASCII.GetBytes('DevJanitor compresses well. ' * 20000)
[IO.File]::WriteAllBytes("$R\compressed\text.txt", $text)
New-Data "$R\compressed\random.bin" 100000 90
Invoke-Tool compact @('/c', '/q', '/i', "$R\compressed\*")

# Sparse: 4 MiB written, then everything but [1 MiB, 1 MiB + 64 KiB) deallocated.
$sparse = "$R\sparse\sparse.bin"
New-Data $sparse 4194304 100
Invoke-Tool fsutil @('sparse', 'setflag', $sparse)
Invoke-Tool fsutil @('sparse', 'setrange', $sparse, '0', '1048576')
Invoke-Tool fsutil @('sparse', 'setrange', $sparse, '1114112', '3080192')

# Reparse points (listed, never followed): a junction and a directory symlink, both on this volume.
New-Dir "$R\reparse"
New-Item -ItemType Junction -Path "$R\reparse\junction" -Target "$R\nested" | Out-Null
New-Item -ItemType SymbolicLink -Path "$R\reparse\dirlink" -Target "$R\nested\a" | Out-Null

# A large folder index: 2000 small (resident) files.
New-Dir "$R\many"
for ($k = 0; $k -lt 2000; $k++) {
    [IO.File]::WriteAllText(("$R\many\file-{0:D4}.txt" -f $k), "file $k")
}

# Flush so the raw volume (read through \\.\X:) has everything on it.
try { Write-VolumeCache -DriveLetter $letter } catch { Write-Warning "Write-VolumeCache: $_" }
Write-Output $R
