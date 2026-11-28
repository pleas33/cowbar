# Builds cowbar's Microsoft Store package: target\store\cowbar-<version>.msix
#
#   powershell -File store\build.ps1 -Name <Package/Identity/Name> -Publisher "CN=..." -PublisherName "..."
#
# The defaults are cowbar's identity from Partner Center → Product management → Product identity.
# Upload the .msix as is: the Store signs it. -SelfSign also signs it with a throwaway
# certificate, so it can be installed on this PC to try before uploading.
param(
    [string]$Name = "cowbar.cowbar",
    [string]$Publisher = "CN=A4DDA9F4-FCB9-46FC-A5AC-A231906B6264",
    [string]$PublisherName = "cowbar",
    [switch]$SelfSign
)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

# The Windows SDK tools (makeappx, signtool): the newest x64 ones installed.
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" |
    Sort-Object FullName -Descending | Select-Object -First 1
if (-not $sdk) { throw "makeappx.exe not found: install the Windows SDK." }
$bin = $sdk.DirectoryName

# The Store build of cowbar.
cargo build --release --features store
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

# Package versions are four numbers; the last must be 0 for the Store.
$ver = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value
$pkgVer = "$ver.0"

if (-not (Test-Path "store\Assets\Square150x150Logo.png")) { & "$PSScriptRoot\make-logos.ps1" }

# Stage the package contents.
$stage = "target\store\pkg"
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$stage\Assets" | Out-Null
Copy-Item target\release\cowbar.exe $stage
Copy-Item LICENSE "$stage\LICENSE.txt"
Copy-Item store\Assets\*.png "$stage\Assets" -Exclude "StoreListing-*"
$manifest = (Get-Content store\AppxManifest.xml -Raw).
    Replace("__IDENTITY_NAME__", $Name).
    Replace("__PUBLISHER__", [Security.SecurityElement]::Escape($Publisher)).
    Replace("__PUBLISHER_DISPLAY_NAME__", [Security.SecurityElement]::Escape($PublisherName)).
    Replace("__VERSION__", $pkgVer)
[IO.File]::WriteAllText("$root\$stage\AppxManifest.xml", $manifest)

$msix = "target\store\cowbar-$ver.msix"
Remove-Item $msix -ErrorAction SilentlyContinue
& "$bin\makeappx.exe" pack /d $stage /p $msix /o
if ($LASTEXITCODE -ne 0) { throw "makeappx failed" }

if ($SelfSign) {
    # A throwaway certificate whose subject matches the manifest's Publisher.
    $cert = Get-ChildItem Cert:\CurrentUser\My | Where-Object { $_.Subject -eq $Publisher } | Select-Object -First 1
    if (-not $cert) {
        $cert = New-SelfSignedCertificate -Type Custom -Subject $Publisher -KeyUsage DigitalSignature `
            -FriendlyName "cowbar test package" -CertStoreLocation Cert:\CurrentUser\My `
            -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")
    }
    & "$bin\signtool.exe" sign /fd SHA256 /sha1 $cert.Thumbprint $msix
    if ($LASTEXITCODE -ne 0) { throw "signtool failed" }
    Export-Certificate -Cert $cert -FilePath "target\store\cowbar-test.cer" | Out-Null
    Write-Host "To install the test package: trust target\store\cowbar-test.cer (as admin:"
    Write-Host "  Import-Certificate -FilePath target\store\cowbar-test.cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople)"
    Write-Host "then double-click the .msix."
}
Write-Host "built $msix ($pkgVer)"
