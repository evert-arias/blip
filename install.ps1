# blip Windows installer
# Usage:
#   irm https://github.com/picogeeks/blip/releases/latest/download/install.ps1 | iex
#
# Environment overrides:
#   $env:BLIP_VERSION      latest (default) or a release tag such as v0.8.0-rc.1
#   $env:BLIP_INSTALL_DIR  install directory (default: $env:LOCALAPPDATA\Programs\blip)

$ErrorActionPreference = 'Stop'

$Repo = 'picogeeks/blip'
$Asset = 'blip-windows-x86_64.exe'
$Version = if ($env:BLIP_VERSION) { $env:BLIP_VERSION } else { 'latest' }
$InstallDir = if ($env:BLIP_INSTALL_DIR) {
    $env:BLIP_INSTALL_DIR
} else {
    Join-Path $env:LOCALAPPDATA 'Programs\blip'
}

if ($Version -ne 'latest' -and $Version -notmatch '^v[0-9]') {
    throw "BLIP_VERSION must be 'latest' or a release tag such as v0.8.0 (got '$Version')."
}

$BaseUrl = if ($Version -eq 'latest') {
    "https://github.com/$Repo/releases/latest/download"
} else {
    "https://github.com/$Repo/releases/download/$Version"
}

$AssetUrl = "$BaseUrl/$Asset"
$SumsUrl = "$BaseUrl/SHA256SUMS"

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("blip-install-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $TmpDir | Out-Null

try {
    $TmpBin = Join-Path $TmpDir $Asset
    $TmpSums = Join-Path $TmpDir 'SHA256SUMS'

    Write-Host "Downloading $Asset ($Version)..."
    Invoke-WebRequest -Uri $AssetUrl -OutFile $TmpBin -UseBasicParsing
    Invoke-WebRequest -Uri $SumsUrl -OutFile $TmpSums -UseBasicParsing

    $Expected = $null
    foreach ($Line in Get-Content -Path $TmpSums) {
        $Parts = $Line.Trim() -split '\s+'
        if ($Parts.Length -ge 2 -and $Parts[1] -eq $Asset) {
            $Expected = $Parts[0].ToLowerInvariant()
            break
        }
    }
    if (-not $Expected) {
        throw "Could not find checksum for $Asset in SHA256SUMS."
    }

    $Actual = (Get-FileHash -Path $TmpBin -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($Actual -ne $Expected) {
        throw "SHA256 checksum mismatch for $Asset (expected $Expected, got $Actual)."
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $Dest = Join-Path $InstallDir 'blip.exe'
    Move-Item -Path $TmpBin -Destination $Dest -Force

    # Add install directory to the user's PATH if not already present.
    $UserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $PathEntries = if ($UserPath) { $UserPath -split ';' | Where-Object { $_ } } else { @() }
    if ($PathEntries -notcontains $InstallDir) {
        $NewPath = (@($PathEntries) + $InstallDir) -join ';'
        [Environment]::SetEnvironmentVariable('Path', $NewPath, 'User')
        $env:Path = "$env:Path;$InstallDir"
        Write-Host "Added $InstallDir to your User PATH (restart your terminal to pick it up everywhere)."
    }

    $VerOut = & $Dest --version 2>&1
    Write-Host "Installed $VerOut to $Dest"
}
finally {
    if (Test-Path $TmpDir) {
        Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
