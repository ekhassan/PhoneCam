# Builds out\phonecam-obs.dll. Needs git, LLVM and the Windows SDK, but not OBS itself.
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$llvm = if ($env:LLVM_BIN) { $env:LLVM_BIN } else { 'C:\Program Files\LLVM\bin' }
$out = "$here\out"
$obs = "$out\obs-studio"
function Invoke-Tool($exe) {
    & $exe @args
    if ($LASTEXITCODE) { throw "$exe failed ($LASTEXITCODE)" }
}

New-Item -ItemType Directory -Force $out | Out-Null
if (-not (Test-Path "$obs\libobs\obs-module.h")) {
    # Headers only. A plugin built for 33.0 also loads in later OBS versions.
    $ErrorActionPreference = 'Continue' # git writes progress to stderr
    git clone -q -c advice.detachedHead=false --depth 1 --filter=blob:none --sparse -b 33.0.3 https://github.com/obsproject/obs-studio.git $obs
    git -C $obs sparse-checkout set libobs
    $ErrorActionPreference = 'Stop'
}
Invoke-Tool "$llvm\llvm-lib.exe" /nologo "/def:$here\obs.def" /machine:x64 "/out:$out\obs.lib"
Invoke-Tool "$llvm\clang-cl.exe" /nologo /O2 /MT /LD /utf-8 /D_CRT_SECURE_NO_WARNINGS /W4 /WX -fuse-ld=lld "/I$here\shim" /imsvc "$obs\libobs" `
    "$here\phonecam.c" "/Fo$out\" "/Fe$out\phonecam-obs.dll" /link "$out\obs.lib" dxguid.lib shell32.lib
Get-Item "$out\phonecam-obs.dll" | Select-Object Name, Length
