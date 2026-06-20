$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    npm test
    if ($LASTEXITCODE -ne 0) { throw 'Frontend tests failed' }
    npm run build
    if ($LASTEXITCODE -ne 0) { throw 'Frontend build failed' }
    cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
    if ($LASTEXITCODE -ne 0) { throw 'Rust formatting failed' }
    cargo test --manifest-path src-tauri/Cargo.toml
    if ($LASTEXITCODE -ne 0) { throw 'Rust tests failed' }
    npm run windows:release
    if ($LASTEXITCODE -ne 0) { throw 'Windows release failed' }
    npm run android:debug
    if ($LASTEXITCODE -ne 0) { throw 'Android debug build failed' }

    $artifacts = @(
        'src-tauri\target\release\mimo_novel_reader.exe',
        'src-tauri\gen\android\app\build\outputs\apk\universal\debug\app-universal-debug.apk'
    )
    foreach ($relative in $artifacts) {
        $path = Join-Path $root $relative
        if (-not (Test-Path -LiteralPath $path)) { throw "Artifact not found: $relative" }
        $file = Get-Item -LiteralPath $path
        $hash = Get-FileHash -LiteralPath $path -Algorithm SHA256
        Write-Output ("{0}  {1} bytes  SHA256 {2}" -f $file.FullName, $file.Length, $hash.Hash)
    }
} finally {
    Pop-Location
}
