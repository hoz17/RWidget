param([string]$FlatBlueArchive)

$ErrorActionPreference = 'Stop'
if ($FlatBlueArchive) {
    $FlatBlueArchive = (Get-Item -LiteralPath $FlatBlueArchive).FullName
}
Push-Location -LiteralPath $PSScriptRoot
try {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw "Cargo failed ($LASTEXITCODE)" }
    $dist = Join-Path $PSScriptRoot 'dist'
    [void][IO.Directory]::CreateDirectory($dist)
    $exe = Join-Path $dist 'RWidget.exe'
    Copy-Item -LiteralPath 'target\release\rwidget.exe' -Destination $exe
    $marker = Join-Path $PSScriptRoot 'target\portable.ini'
    Set-Content -LiteralPath $marker -Value '; RWidget portable mode' -Encoding Ascii
    $zip = Join-Path $dist 'RWidget-portable-x64.zip'
    Compress-Archive -LiteralPath $exe,$marker,'README.md','Skins' -DestinationPath $zip -CompressionLevel Optimal -Force
    $artifacts = @($exe, $zip)
    if ($FlatBlueArchive) {
        # Import into a clean build folder. Never archive the user's active library.
        $stage = Join-Path $PSScriptRoot ('target\flat-package-' + [guid]::NewGuid().ToString('N'))
        cargo run --release --locked -- --import $FlatBlueArchive $stage
        if ($LASTEXITCODE -ne 0) { throw "Skin import failed ($LASTEXITCODE)" }
        $skins = Join-Path $stage 'Skins'
        $theme = Get-ChildItem -LiteralPath $skins -Directory | Where-Object {
            (Test-Path -LiteralPath (Join-Path $_.FullName 'Flat Blue Theme\Time\24h\Time - Blue.ini')) -and
            (Test-Path -LiteralPath (Join-Path $_.FullName 'Flat Blue Theme\Visualizer\Visualizer.ini'))
        }
        if (!$theme) { throw 'Flat Blue Theme not found in this archive' }
        $personal = Join-Path $dist 'RWidget-FlatBlue-x64.zip'
        Compress-Archive -LiteralPath $exe,$marker,'README.md',$skins -DestinationPath $personal -CompressionLevel Optimal -Force
        $artifacts += $personal
    }
    Get-FileHash -LiteralPath $artifacts -Algorithm SHA256 |
        ForEach-Object { '{0}  {1}' -f $_.Hash, [IO.Path]::GetFileName($_.Path) } |
        Set-Content -LiteralPath (Join-Path $dist 'SHA256SUMS.txt') -Encoding Ascii
    Get-Item -LiteralPath $artifacts | Select-Object FullName,Length
} finally {
    Pop-Location
}
