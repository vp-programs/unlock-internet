$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$ver = (Get-Content (Join-Path $root "version.txt") -Raw).Trim()
if (-not $ver) { $ver = "0.0" }

$dist = Join-Path $root "dist"
$setup = Join-Path $dist "UnlockInternet-Setup-$ver.exe"

$work = Join-Path $env:TEMP "opencode\unlock-installer-build"
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item $setup -Force -ErrorAction SilentlyContinue
$build = Join-Path $work "build"
$stage = Join-Path $work "stage"
New-Item -ItemType Directory -Force -Path $build, $dist, $stage | Out-Null

Copy-Item (Join-Path $root "target\release\unlock-internet.exe") (Join-Path $stage "unlock-internet.exe")
Copy-Item (Join-Path $root "version.txt") (Join-Path $stage "version.txt")
Copy-Item (Join-Path $root "icon.ico") (Join-Path $stage "icon.ico")
robocopy (Join-Path $root "zapret") (Join-Path $stage "zapret") /E /NFL /NDL /NJH /NJS | Out-Null
if ($LASTEXITCODE -ge 8) { throw "robocopy zapret failed: $LASTEXITCODE" }
robocopy (Join-Path $root "tgproxy") (Join-Path $stage "tgproxy") /E /NFL /NDL /NJH /NJS | Out-Null
if ($LASTEXITCODE -ge 8) { throw "robocopy tgproxy failed: $LASTEXITCODE" }

Remove-Item (Join-Path $stage "zapret\versions") -Recurse -Force -ErrorAction SilentlyContinue
Get-ChildItem $stage -Recurse -File -Include *.log,*.pid,*.tmp,*.temp | Remove-Item -Force
Remove-Item (Join-Path $stage "zapret\utils\*.enabled") -Force -ErrorAction SilentlyContinue

tar -czf (Join-Path $build "dist.tar.gz") -C $stage .
if ($LASTEXITCODE -ne 0) { throw "tar failed: $LASTEXITCODE" }

Copy-Item (Join-Path $PSScriptRoot "install.bat") (Join-Path $build "install.bat")

$target = Join-Path $work ("UnlockInternet-Setup-" + $ver + ".exe")
$sed = @"
[Strings]
FriendlyName=Unlock Internet Setup
AppLaunched=cmd /c install.bat
FinishMessage=Unlock Internet $ver is installed. Autostart is enabled. Shortcuts: Desktop and Start Menu.
TargetName=$target
FILE0="install.bat"
FILE1="dist.tar.gz"

[Version]
Class=IEXPRESS
SEDVersion=3

[Options]
PackagePurpose=InstallApp
ShowInstallProgramWindow=0
HideExtractAnimation=1
UseLongFileName=1
InsideCompressed=0
CAB_FixedSize=0
CAB_ResvCodeSigning=0
RebootMode=N
InstallPrompt=This will install Unlock Internet $ver into your user profile. Continue?
DisplayLicense=
FinishMessage=%FinishMessage%
TargetName=%TargetName%
FriendlyName=%FriendlyName%
AppLaunched=%AppLaunched%
PostInstallCmd=<None>
AdminQuietInstCmd=
UserQuietInstCmd=
SourceFiles=SourceFiles

[SourceFiles]
SourceFiles0=$build

[SourceFiles0]
%FILE0%=
%FILE1%=
"@
Set-Content (Join-Path $work "setup.sed") $sed

& C:\Windows\System32\iexpress.exe /N (Join-Path $work "setup.sed") /Q
for ($i = 0; $i -lt 60; $i++) {
    if (Test-Path $target) { break }
    Start-Sleep -Milliseconds 1000
}
if (-not (Test-Path $target)) { throw "iexpress did not produce $target" }
Move-Item $target $setup
$mb = [math]::Round((Get-Item $setup).Length / 1MB, 1)
Write-Output "OK: $setup ($mb MB)"