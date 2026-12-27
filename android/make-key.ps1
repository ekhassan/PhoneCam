# Makes the key that signs the Android app and gives it to GitHub. Run it once, yourself:
#
#   powershell -ExecutionPolicy Bypass -File android\make-key.ps1
#
# Keep the file and its password safe, in two places. Phones only accept updates signed with the
# same key, so losing it means everybody has to remove the app and install it again.
param([string]$File = "$HOME\PhoneCam-release-key.p12")
$ErrorActionPreference = 'Stop'
$exists = Test-Path $File
$ask = if ($exists) { "Password of $File" } else { 'New password (12 or more letters, digits or signs)' }
function Read-Password($text) { [Net.NetworkCredential]::new('', (Read-Host $text -AsSecureString)).Password }
$env:PHONECAM_PASSWORD = Read-Password $ask
Push-Location $PSScriptRoot # gh finds the project by the folder
try {
    if ($exists) {
        & keytool -list -keystore $File -alias phonecam -storepass:env PHONECAM_PASSWORD | Out-Null
        if ($LASTEXITCODE) { throw 'wrong password' }
    } else {
        if ($env:PHONECAM_PASSWORD -cnotmatch '^[!-~]{12,}$') { throw 'too short, or it has spaces or special letters' }
        if ($env:PHONECAM_PASSWORD -cne (Read-Password 'Again')) { throw 'the passwords differ' }
        & keytool -genkeypair -keystore $File -storetype PKCS12 -alias phonecam -keyalg RSA -keysize 4096 `
            -validity 20000 -dname 'CN=PhoneCam' -storepass:env PHONECAM_PASSWORD
        if ($LASTEXITCODE) { throw 'keytool failed' }
    }
    [Convert]::ToBase64String([IO.File]::ReadAllBytes($File)) | gh secret set ANDROID_KEYSTORE
    if ($LASTEXITCODE) { throw 'gh failed; is the project on GitHub yet?' }
    $env:PHONECAM_PASSWORD | gh secret set ANDROID_KEYSTORE_PASSWORD
    if ($LASTEXITCODE) { throw 'gh failed' }
    "Done. Now back up $File and its password."
} finally {
    Pop-Location
    $env:PHONECAM_PASSWORD = $null
}
