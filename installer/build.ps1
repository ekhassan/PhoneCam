# Builds target\installer\PhoneCam-setup.exe. Needs Inno Setup 6.3 or later (set ISCC to its
# ISCC.exe if it isn't on PATH), and ffmpeg\build.sh and obs-plugin\build.ps1 must have run.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$out = "$root\target\installer"
$files = "$out\files"
$version = (Select-String -Path "$root\CHANGELOG.md" -Pattern '^## \[(\d+\.\d+\.\d+)\]')[0].Matches[0].Groups[1].Value
$iscc = if ($env:ISCC) { $env:ISCC } else { 'ISCC.exe' }

# The C runtime goes inside, so users don't need Microsoft's separate package.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
& cargo build --release --manifest-path "$root\Cargo.toml" --target-dir $out -p phonecam-desktop --bin phonecam -p phonecam-vcam --lib
if ($LASTEXITCODE) { throw 'cargo failed' }

New-Item -ItemType Directory -Force $files | Out-Null
Copy-Item "$out\release\phonecam.exe", "$out\release\phonecam_vcam.dll", "$root\ffmpeg\out\avcodec-62.dll",
    "$root\ffmpeg\out\avutil-60.dll", "$root\obs-plugin\out\phonecam-obs.dll" $files
Copy-Item "$root\LICENSE" "$files\LICENSE.txt"
Copy-Item "$root\obs-plugin\LICENSE" "$files\LICENSE-obs-plugin.txt"
Copy-Item "$root\ffmpeg\out\COPYING.LGPLv2.1" "$files\LICENSE-ffmpeg.txt"
Copy-Item "$PSScriptRoot\LICENSE-third-party.txt" $files
Copy-Item "$root\desktop\fonts\OFL.txt" "$files\LICENSE-font.txt"
& $iscc /Qp "/DVersion=$version" "$PSScriptRoot\phonecam.iss"
if ($LASTEXITCODE) { throw 'Inno Setup failed' }
Get-Item "$out\PhoneCam-setup.exe" | Select-Object Name, Length
