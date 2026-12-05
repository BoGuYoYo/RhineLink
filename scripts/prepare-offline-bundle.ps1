# RhineLink Scheme B: Fetch & SHA-256 verify offline All-in-One runtime bundle
# Supports:
#   -NetworkEngine easytier  (Default: Zero-Tailscale green All-in-One ~75-85 MB, no MSI sub-installer!)
#   -NetworkEngine tailscale (Classic: Tailscale MSI + Moonlight + Sunshine ~211 MB)
param(
    [ValidateSet("easytier", "tailscale")]
    [string]$NetworkEngine = "easytier"
)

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
        [string]$DestPath,
        [string]$GhRepo = "",
        [string]$GhTag = ""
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
    if ($LASTEXITCODE -ne 0 -and -not [string]::IsNullOrWhiteSpace($GhRepo) -and -not [string]::IsNullOrWhiteSpace($GhTag)) {
        Write-Host "[RETRY via gh] $Name <- $GhRepo ($GhTag)"
        Remove-Item $DestPath -Force -EA 0
        & gh release download $GhTag -R $GhRepo -p $Name -D (Split-Path -Parent $DestPath) --clobber
        if ($LASTEXITCODE -ne 0) {
            throw "Download failed for $Name via both curl and gh (exit $LASTEXITCODE)"
        }
    } elseif ($LASTEXITCODE -ne 0) {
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

Write-Host "Preparing RhineLink Scheme B Offline Bundle (NetworkEngine=$NetworkEngine)..."

# 1. Always resolve & verify Moonlight + Sunshine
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

$mlZip = Join-Path $cacheDir $mlAsset.name
$ssZip = Join-Path $cacheDir $ssAsset.name
Get-VerifiedFile -Name $mlAsset.name -Url $mlAsset.browser_download_url -ExpectedSha256 $mlSha -DestPath $mlZip -GhRepo "moonlight-stream/moonlight-qt" -GhTag $mlRel.tag_name
Get-VerifiedFile -Name $ssAsset.name -Url $ssAsset.browser_download_url -ExpectedSha256 $ssSha -DestPath $ssZip -GhRepo "SunshineStream/Sunshine" -GhTag $ssRel.tag_name

$mlOut = Join-Path $bundleRoot "moonlight"
$ssOut = Join-Path $bundleRoot "sunshine"
$etOut = Join-Path $bundleRoot "easytier"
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

# 2. Bundle selected network engine (EasyTier green runtime OR Tailscale MSI)
$manifestObj = [ordered]@{
    edition = $NetworkEngine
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
}

if ($NetworkEngine -eq "easytier") {
    # Clean Tailscale MSI dir so EasyTier edition stays lean (~75-85 MB, zero MSI)
    if (Test-Path $instOut) { Remove-Item $instOut -Recurse -Force }

    $etJson = & gh api repos/EasyTier/EasyTier/releases/latest
    if ($LASTEXITCODE -ne 0) { throw "gh api failed for EasyTier (exit $LASTEXITCODE)" }
    $etRel = $etJson | ConvertFrom-Json
    $etAsset = $etRel.assets | Where-Object { $_.name -match "(?i)windows.*x86_64.*\.zip$" -and $_.name -notmatch "gui" } | Select-Object -First 1
    if (-not $etAsset) { throw "EasyTier windows-x86_64 zip not found" }
    $etSha = ($etAsset.digest -replace "^sha256:", "").Trim().ToLowerInvariant()

    $etZip = Join-Path $cacheDir $etAsset.name
    Get-VerifiedFile -Name $etAsset.name -Url $etAsset.browser_download_url -ExpectedSha256 $etSha -DestPath $etZip -GhRepo "EasyTier/EasyTier" -GhTag $etRel.tag_name

    Write-Host "Extracting EasyTier Portable (core + cli + wintun + Packet) -> $etOut"
    $etStage = "${etOut}_raw_$([guid]::NewGuid().ToString('N').Substring(0,8))"
    Expand-FlattenedZip -ZipPath $etZip -TargetDir $etStage
    if (Test-Path $etOut) { Remove-Item $etOut -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $etOut | Out-Null

    # Keep only required runtime files; omit unused easytier-web*.exe (~46 MB savings)
    $requiredEtFiles = @("easytier-core.exe", "easytier-cli.exe", "wintun.dll", "Packet.dll", "WinDivert64.sys")
    foreach ($rf in $requiredEtFiles) {
        $found = Get-ChildItem -Path $etStage -Filter $rf -Recurse | Select-Object -First 1
        if (-not $found) {
            Remove-Item $etStage -Recurse -Force -EA 0
            throw "Required EasyTier file missing from official archive: $rf"
        }
        Copy-Item $found.FullName (Join-Path $etOut $rf) -Force
    }
    Remove-Item $etStage -Recurse -Force -EA 0

    $etReceipt = @{
        component = "easytier"
        version = $etRel.tag_name
        asset_name = $etAsset.name
        sha256 = $etSha
        executable_rel = "easytier-core.exe"
        installed_at = (Get-Date).ToUniversalTime().ToString("o")
    } | ConvertTo-Json
    Write-Utf8NoBom -Path (Join-Path $etOut "managed.json") -Content $etReceipt

    $manifestObj["easytier"] = @{
        version = $etRel.tag_name
        asset_name = $etAsset.name
        sha256 = $etSha
        source = "https://github.com/EasyTier/EasyTier"
        license = "Apache-2.0"
    }
} else {
    if (Test-Path $etOut) { Remove-Item $etOut -Recurse -Force }

    $tsManifest = Invoke-RestMethod "https://pkgs.tailscale.com/stable/?mode=json" -TimeoutSec 20
    $tsFile = $tsManifest.MSIs.amd64
    if (-not $tsFile -or -not $tsFile.EndsWith(".msi")) { throw "Tailscale amd64 MSI not found" }
    $tsVer = if (-not [string]::IsNullOrWhiteSpace($tsManifest.MSIsVersion)) { $tsManifest.MSIsVersion } else { $tsManifest.Version }
    $tsUrl = "https://pkgs.tailscale.com/stable/$tsFile"
    $tsShaRaw = (Invoke-WebRequest "$tsUrl.sha256" -TimeoutSec 20).Content.Trim()
    $tsSha = ($tsShaRaw -split "\s+")[0].ToLowerInvariant()

    $tsMsi = Join-Path $cacheDir $tsFile
    Get-VerifiedFile -Name $tsFile -Url $tsUrl -ExpectedSha256 $tsSha -DestPath $tsMsi

    New-Item -ItemType Directory -Force -Path $instOut | Out-Null
    Copy-Item $tsMsi (Join-Path $instOut "tailscale-setup-amd64.msi") -Force

    $manifestObj["tailscale"] = @{
        version = "v$tsVer"
        asset_name = $tsFile
        bundled_rel = "installers/tailscale-setup-amd64.msi"
        sha256 = $tsSha
        source = "https://github.com/tailscale/tailscale"
        license = "BSD-3-Clause"
    }
}

# 3. License texts + manifest (UTF-8 without BOM)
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

$manifestJson = $manifestObj | ConvertTo-Json -Depth 4
Write-Utf8NoBom -Path (Join-Path $bundleRoot "BUNDLE_MANIFEST.json") -Content $manifestJson

Write-Host "All-in-One offline bundle ($NetworkEngine) ready at: $bundleRoot"
Get-ChildItem $bundleRoot | Select-Object Name
