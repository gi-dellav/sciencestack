# Install sciencestack from GitHub Releases on Windows.
#
#   irm https://raw.githubusercontent.com/gi-dellav/sciencestack/main/install.ps1 | iex
#
# Env: SCIENCESTACK_VERSION (default: latest), SCIENCESTACK_INSTALL_DIR
# (default: %LOCALAPPDATA%\sciencestack\bin).
$ErrorActionPreference = 'Stop'

$repo = 'gi-dellav/sciencestack'
$bin = 'sciencestack'
$version = if ($env:SCIENCESTACK_VERSION) { $env:SCIENCESTACK_VERSION } else { 'latest' }

if (-not [Environment]::Is64BitOperatingSystem) {
    throw 'sciencestack has no 32-bit Windows build'
}
$target = 'x86_64-pc-windows-msvc'

if ($version -eq 'latest') {
    $latest = Invoke-WebRequest "https://github.com/$repo/releases/latest" -UseBasicParsing
    $version = $latest.BaseResponse.RequestMessage.RequestUri.Segments[-1].TrimEnd('/')
    if (-not $version) { throw 'could not resolve the latest release' }
}

$url = "https://github.com/$repo/releases/download/$version/$bin-$target.zip"
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ([System.IO.Path]::GetRandomFileName())
New-Item -ItemType Directory -Path $tmp | Out-Null

try {
    Write-Host "downloading $url"
    $zip = Join-Path $tmp "$bin.zip"
    Invoke-WebRequest $url -OutFile $zip -UseBasicParsing
    Expand-Archive -Path $zip -DestinationPath $tmp -Force

    $dest = if ($env:SCIENCESTACK_INSTALL_DIR) {
        $env:SCIENCESTACK_INSTALL_DIR
    } else {
        Join-Path $env:LOCALAPPDATA "$bin\bin"
    }
    New-Item -ItemType Directory -Path $dest -Force | Out-Null

    Copy-Item (Join-Path $tmp "$bin.exe") (Join-Path $dest "$bin.exe") -Force
    Write-Host "installed $version to $dest\$bin.exe"

    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if ($userPath -notlike "*$dest*") {
        Write-Host "add $dest to your PATH:  setx PATH `"%PATH%;$dest`""
    }
} finally {
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
