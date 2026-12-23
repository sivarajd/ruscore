# Make the portable .zip and, with Inno Setup 6, the installer.
param(
    [Parameter(Mandatory)] [string] $Program,
    [Parameter(Mandatory)] [string] $Notices,
    [Parameter(Mandatory)] [ValidateSet("x64", "arm64")] [string] $Arch,
    [Parameter(Mandatory)] [string] $Out,
    # Leave the installer out, for a computer without Inno Setup.
    [switch] $PortableOnly
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
$Program = (Resolve-Path $Program).Path
$Notices = (Resolve-Path $Notices).Path
$Out = (New-Item -ItemType Directory -Force $Out).FullName
# Read from Cargo.toml: a program for the other processor cannot be asked.
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "(.+?)"').Groups[1].Value

$name = "RuScore-$version-windows-$Arch"
$work = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid())
$folder = New-Item -ItemType Directory (Join-Path $work $name)
try {
    Copy-Item $Program "$folder\ruscore.exe"
    Copy-Item "$root\packaging\README.txt" $folder
    Copy-Item "$root\LICENSE" "$folder\LICENSE.txt"
    Copy-Item $Notices "$folder\THIRD-PARTY-LICENSES.html"
    Compress-Archive $folder "$Out\$name-portable.zip" -Force
} finally {
    Remove-Item -Recurse -Force $work
}
if ($PortableOnly) { return }

$places = "${env:ProgramFiles(x86)}", $env:ProgramFiles, "$env:LOCALAPPDATA\Programs"
$iscc = $places | ForEach-Object { "$_\Inno Setup 6\ISCC.exe" } | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 is not installed" }
& $iscc /Qp "/DVersion=$version" "/DArch=$Arch" "/DProgram=$Program" "/DNotices=$Notices" "/DOut=$Out" "$PSScriptRoot\ruscore.iss"
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed" }
