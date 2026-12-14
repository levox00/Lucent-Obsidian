# Lucent Obsidian release: the size-optimized exe (profile `dist`: opt-level "z", thin LTO, stripped), its NSIS
# installer LucentObsidian_<version>_x64-setup.exe and the installer's SHA-256.
#
#   powershell -ExecutionPolicy Bypass -File lucent-optimized\scripts\build-release.ps1
#
# -Sign writes <setup>.sig and latest.json for the levox00 fork. Publish both
# alongside the installer and checksum. The Tauri CLI must support --app-version.
param(
    [switch]$SkipBuild,
    [switch]$Sign,
    [string]$Notes = "",
    [string]$MakeNsis = "",
    [string]$TauriCli = ""
)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$manifest = Join-Path $root "Cargo.toml"

$meta = cargo metadata --format-version 1 --no-deps --manifest-path $manifest | ConvertFrom-Json
$version = ($meta.packages | Where-Object name -eq "lucent-app").version
$target = $meta.target_directory

if (-not $SkipBuild) {
    cargo build --locked --profile dist -p lucent-app --manifest-path $manifest
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}
$exe = Join-Path $target "dist\lucent-obsidian.exe"
if (-not (Test-Path $exe)) { throw "$exe not found" }

if (-not $MakeNsis) {
    $found = Get-Command makensis -ErrorAction SilentlyContinue
    $MakeNsis = if ($found) { $found.Source } else { Join-Path $env:LOCALAPPDATA "tauri\NSIS\makensis.exe" }
}
if (-not (Test-Path $MakeNsis)) { throw "makensis not found (install NSIS 3 or pass -MakeNsis)" }

$outDir = Join-Path $target "dist\bundle\nsis"
New-Item -ItemType Directory -Force $outDir | Out-Null
$setup = Join-Path $outDir "LucentObsidian_${version}_x64-setup.exe"
& $MakeNsis /V2 /INPUTCHARSET UTF8 "/DVERSION=$version" "/DEXE=$exe" "/DOUTFILE=$setup" (Join-Path $root "packaging\nsis\installer.nsi")
if ($LASTEXITCODE -ne 0) { throw "makensis failed" }

$hash = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
Set-Content -Path "$setup.sha256" -Value "$hash  $(Split-Path $setup -Leaf)" -Encoding ascii -NoNewline

if ($Sign) {
    $signing = Join-Path $env:LOCALAPPDATA "Lucent-Obsidian-Signing"
    if (!$TauriCli) { $TauriCli = Join-Path $signing "tools\node_modules\.bin\tauri.cmd" }
    if (!(Test-Path -LiteralPath $TauriCli)) { throw "Pass -TauriCli with the path to the Tauri CLI." }
    # A local DPAPI key belongs to the Windows user who created it. Load it
    # only for the signer. CI can supply the fork key through Tauri's variables.
    $localKey = !$env:TAURI_SIGNING_PRIVATE_KEY -and !$env:TAURI_SIGNING_PRIVATE_KEY_PATH
    try {
        if ($localKey) {
            $encrypted = Get-Content -LiteralPath (Join-Path $signing "levox00.key.dpapi") -Raw
            $secure = ConvertTo-SecureString $encrypted.Trim()
            $env:TAURI_SIGNING_PRIVATE_KEY = [Net.NetworkCredential]::new("", $secure).Password
        }
        & $TauriCli signer sign --app-version $version $setup | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "Fork update signing failed." }
    } finally {
        if ($localKey) { Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY -ErrorAction SilentlyContinue }
    }
    $name = Split-Path $setup -Leaf
    $feed = [ordered]@{
        version  = $version
        notes    = $Notes
        pub_date = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
        platforms = [ordered]@{
            "windows-x86_64" = [ordered]@{
                url       = "https://github.com/levox00/Lucent-Obsidian/releases/download/v$version/$name"
                signature = (Get-Content -Raw "$setup.sig").Trim()
                sha256    = $hash
            }
        }
    }
    # No BOM (Windows PowerShell's utf8 writes one, which the updater's JSON parser refuses).
    [IO.File]::WriteAllText((Join-Path $outDir "latest.json"), ($feed | ConvertTo-Json -Depth 4))
    $previousDir = $env:LUCENT_RELEASE_DIR
    try {
        $env:LUCENT_RELEASE_DIR = $outDir
        cargo test --locked --manifest-path $manifest -p lucent-app signed_fork_release -- --ignored
        if ($LASTEXITCODE -ne 0) { throw "Fork update verification failed." }
    } finally {
        $env:LUCENT_RELEASE_DIR = $previousDir
    }
}

$exeKb = [math]::Round((Get-Item $exe).Length / 1KB)
$setupKb = [math]::Round((Get-Item $setup).Length / 1KB)
Write-Host "exe        $exe ($exeKb KB)"
Write-Host "installer  $setup ($setupKb KB)"
Write-Host "SHA-256    $hash"
