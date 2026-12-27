# Installs PhoneCam silently, checks it, removes it and checks that nothing stays behind.
# For the build machine only: on your own PC it would remove your PhoneCam.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'this test removes PhoneCam, so it only runs on GitHub' }
$setup = "$(Split-Path $PSScriptRoot)\target\installer\PhoneCam-setup.exe"
$app = "$env:ProgramFiles\PhoneCam"
$plugin = "$env:ProgramData\obs-studio\plugins\phonecam-obs\bin\64bit\phonecam-obs.dll"
$class = 'HKLM:\Software\Classes\CLSID\{8C2C13AB-5FC4-4A2F-A70F-5BB7814A096E}'
$entry = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{5E0A3F0B-6C0E-4D1C-9A55-2C1B6B1D7C11}_is1'
$parts = "$app\phonecam.exe", "$app\avcodec-62.dll", "$app\avutil-60.dll", "$app\phonecam_vcam.dll", $plugin, $class, $entry

function Invoke-Silent($exe) {
    $p = Start-Process $exe -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru
    if ($p.ExitCode) { throw "$exe ended with $($p.ExitCode)" }
}

Invoke-Silent $setup
$missing = $parts | Where-Object { -not (Test-Path $_) }
if ($missing) { throw "not installed: $($missing -join ', ')" }
"installed version $((Get-ItemProperty $entry).DisplayVersion)"
Invoke-Silent $setup # an update over itself

Invoke-Silent "$app\unins000.exe"
$left = @($parts) + $app | Where-Object { Test-Path $_ }
if ($left) { throw "left behind: $($left -join ', ')" }
'removed completely'
