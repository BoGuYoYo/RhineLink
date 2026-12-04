# RhineLink Scheme B: Fetch & SHA-256 verify offline All-in-One runtime bundle
# Populates src-tauri/bundled-runtime/ for NSIS All-in-One packaging.
$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$bundleRoot = Join-Path $repoRoot "src-tauri\bundled-runtime"
$cacheDir = Join-Path $repoRoot "src-tauri\target\offline-cache"
New-Item -ItemType Directory -Force -Path $bundleRoot, $cacheDir | Out-Null

function Write-Utf8NoBom {
    param(
        [string]$Path,
        [string]$Content
    )
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $Content, $utf8NoBom)
}

function Get-VerifiedFile {
    param(
        [string]$Name,
        [string]$Url,
        [string]$ExpectedSha256,
        [string]$DestPath
    )
    if ([string]::IsNullOrWhiteSpace($ExpectedSha256) -or $ExpectedSha256.Length -ne 64) {
        throw "Fail-Closed: missing valid 64-hex SHA-256 for $Name"
    }
    $ExpectedSha256 = $ExpectedSha256.ToLowerInvariant()

    if (Test-Path $DestPath) {
        $existingHash = (Get-FileHash $DestPath -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($existingHash -eq $ExpectedSha256) {
            Write-Host "[CACHE OK] $Name ($existingHash)"
            return
        }
        Remove-Item $DestPath -Force
    }

    Write-Host "[DOWNLOAD] $Name <- $Url"
    & curl.exe -fL --retry 3 --connect-timeout 20 -o $DestPath $Url
    if ($LASTEXITCODE -ne 0) {
        throw "Download failed for $Name (curl exit $LASTEXITCODE)"
    }

    $actualHash = (Get-FileHash $DestPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualHash -ne $ExpectedSha256) {
        Remove-Item $DestPath -Force -EA 0
        throw "SHA-256 mismatch for $Name! expected=$ExpectedSha256 actual=$actualHash"
    }
    Write-Host "[SHA256 OK] $Name ($actualHash)"
}

function Expand-FlattenedZip {
    param([string]$ZipPath, [string]$TargetDir)
    $stage = "${TargetDir}_stage_$([guid]::NewGuid().ToString('N').Substring(0,8))"
    New-Item -ItemType Directory -Force -Path $stage | Out-Null
    Expand-Archive -Path $ZipPath -DestinationPath $stage -Force

    $topItems = Get-ChildItem -Path $stage
    $srcDir = $stage
    if ($topItems.Count -eq 1 -and $topItems[0].PSIsContainer) {
        $srcDir = $topItems[0].FullName
    }

    if (Test-Path $TargetDir) { Remove-Item $TargetDir -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $TargetDir | Out-Null
    Get-ChildItem -Path $srcDir | Move-Item -Destination $TargetDir -Force
    Remove-Item $stage -Recurse -Force -EA 0
}

# 1. Resolve official release metadata + SHA-256 digests
Write-Host "Resolving latest official releases..."
$mlJson = & gh api repos/moonlight-stream/moonlight-qt/releases/latest
if ($LASTEXITCODE -ne 0) { throw "gh api failed for moonlight-qt (exit $LASTEXITCODE)" }
$mlRel = $mlJson | ConvertFrom-Json
$mlAsset = $mlRel.assets | Where-Object { $_.name -match "(?i)portable.*x64.*\.zip$" } | Select-Object -First 1
if (-not $mlAsset) { throw "Moonlight x64 portable zip not found" }
$mlSha = ($mlAsset.digest -replace "^sha256:", "").Trim().ToLowerInvariant()

$ssJson = & gh api repos/SunshineStream/Sunshine/releases/latest
if ($LASTEXITCODE -ne 0) { throw "gh api failed for Sunshine (exit $LASTEXITCODE)" }
$ssRel = $ssJson | ConvertFrom-Json
$ssAsset = $ssRel.assets | Where-Object { $_.name -match "(?i)windows.*amd64.*\.zip$" -and $_.name -notmatch "debug" } | Select-Object -First 1
if (-not $ssAsset) { throw "Sunshine Windows AMD64 portable zip not found" }
$ssSha = ($ssAsset.digest -replace "^sha256:", "").Trim().ToLowerInvariant()

$tsManifest = Invoke-RestMethod "https://pkgs.tailscale.com/stable/?mode=json" -TimeoutSec 20
$tsFile = $tsManifest.MSIs.amd64
if (-not $tsFile -or -not $tsFile.EndsWith(".msi")) { throw "Tailscale amd64 MSI not found" }
$tsVer = if (-not [string]::IsNullOrWhiteSpace($tsManifest.MSIsVersion)) { $tsManifest.MSIsVersion } else { $tsManifest.Version }
$tsUrl = "https://pkgs.tailscale.com/stable/$tsFile"
$tsShaRaw = (Invoke-WebRequest "$tsUrl.sha256" -TimeoutSec 20).Content.Trim()
$tsSha = ($tsShaRaw -split "\s+")[0].ToLowerInvariant()

# 2. Download & verify all three official archives
$mlZip = Join-Path $cacheDir $mlAsset.name
$ssZip = Join-Path $cacheDir $ssAsset.name
$tsMsi = Join-Path $cacheDir $tsFile

Get-VerifiedFile -Name $mlAsset.name -Url $mlAsset.browser_download_url -ExpectedSha256 $mlSha -DestPath $mlZip
Get-VerifiedFile -Name $ssAsset.name -Url $ssAsset.browser_download_url -ExpectedSha256 $ssSha -DestPath $ssZip
Get-VerifiedFile -Name $tsFile -Url $tsUrl -ExpectedSha256 $tsSha -DestPath $tsMsi

# 3. Extract portable Moonlight & Sunshine + stage Tailscale MSI
$mlOut = Join-Path $bundleRoot "moonlight"
$ssOut = Join-Path $bundleRoot "sunshine"
$instOut = Join-Path $bundleRoot "installers"

Write-Host "Extracting Moonlight Portable -> $mlOut"
Expand-FlattenedZip -ZipPath $mlZip -TargetDir $mlOut
if (-not (Test-Path (Join-Path $mlOut "Moonlight.exe"))) {
    throw "Moonlight.exe missing after extraction"
}
$mlReceipt = @{
    component = "moonlight"
    version = $mlRel.tag_name
    asset_name = $mlAsset.name
    sha256 = $mlSha
    executable_rel = "Moonlight.exe"
    installed_at = (Get-Date).ToUniversalTime().ToString("o")
} | ConvertTo-Json
Write-Utf8NoBom -Path (Join-Path $mlOut "managed.json") -Content $mlReceipt

Write-Host "Extracting Sunshine Portable -> $ssOut"
Expand-FlattenedZip -ZipPath $ssZip -TargetDir $ssOut
$ssExe = Get-ChildItem -Path $ssOut -Filter "sunshine.exe" -Recurse | Select-Object -First 1
if (-not $ssExe) { throw "sunshine.exe missing after extraction" }
$ssRelExe = $ssExe.FullName.Substring($ssOut.Length + 1)
$ssReceipt = @{
    component = "sunshine"
    version = $ssRel.tag_name
    asset_name = $ssAsset.name
    sha256 = $ssSha
    executable_rel = $ssRelExe
    installed_at = (Get-Date).ToUniversalTime().ToString("o")
} | ConvertTo-Json
Write-Utf8NoBom -Path (Join-Path $ssOut "managed.json") -Content $ssReceipt

New-Item -ItemType Directory -Force -Path $instOut | Out-Null
Copy-Item $tsMsi (Join-Path $instOut "tailscale-setup-amd64.msi") -Force

# 4. Write GPLv3 full license text + third-party notice + bundle manifest (UTF-8 without BOM)
$gplPath = Join-Path $bundleRoot "GPL-3.0.txt"
if (-not (Test-Path $gplPath) -or (Get-Item $gplPath).Length -lt 30000) {
    $gplTmp = "$gplPath.tmp"
    & curl.exe -fL --retry 3 --connect-timeout 15 -o $gplTmp "https://www.gnu.org/licenses/gpl-3.0.txt"
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $gplTmp) -or (Get-Item $gplTmp).Length -lt 30000) {
        Remove-Item $gplTmp -Force -EA 0
        throw "Failed to fetch complete GPL-3.0.txt (curl exit $LASTEXITCODE)"
    }
    Move-Item $gplTmp $gplPath -Force
}

$tpSrc = Join-Path $repoRoot "THIRD_PARTY_LICENSES.md"
if (Test-Path $tpSrc) {
    Copy-Item $tpSrc (Join-Path $bundleRoot "THIRD_PARTY_LICENSES.md") -Force
}

$manifestJson = @{
    generated_at = (Get-Date).ToUniversalTime().ToString("o")
    moonlight = @{
        version = $mlRel.tag_name
        asset_name = $mlAsset.name
        sha256 = $mlSha
        source = "https://github.com/moonlight-stream/moonlight-qt"
        license = "GPL-3.0"
    }
    sunshine = @{
        version = $ssRel.tag_name
        asset_name = $ssAsset.name
        sha256 = $ssSha
        source = "https://github.com/SunshineStream/Sunshine"
        license = "GPL-3.0"
    }
    tailscale = @{
        version = "v$tsVer"
        asset_name = $tsFile
        bundled_rel = "installers/tailscale-setup-amd64.msi"
        sha256 = $tsSha
        source = "https://github.com/tailscale/tailscale"
        license = "BSD-3-Clause"
    }
} | ConvertTo-Json -Depth 4
Write-Utf8NoBom -Path (Join-Path $bundleRoot "BUNDLE_MANIFEST.json") -Content $manifestJson

Write-Host "All-in-One offline bundle ready at: $bundleRoot"
Get-ChildItem $bundleRoot | Select-Object Name
