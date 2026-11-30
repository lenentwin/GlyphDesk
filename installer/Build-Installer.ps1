param(
    [Parameter(Mandatory)] [string] $PackageDirectory,
    [Parameter(Mandatory)] [string] $Version,
    [string] $Rustc = 'rustc',
    [string] $Rc = 'rc.exe'
)
$ErrorActionPreference = 'Stop'
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw 'Expected a semantic version such as 1.5.0.' }
$package = (Resolve-Path -LiteralPath $PackageDirectory).Path
$project = Split-Path -Parent $PSScriptRoot
$media = Join-Path $package 'media'
$files = @('GlyphDesk.exe','README.md','LICENSE','THIRD-PARTY-NOTICES.txt','LGPL-2.1.txt')
foreach ($binary in @('ffmpeg.exe','ffprobe.exe')) {
    if (-not (Test-Path -LiteralPath (Join-Path $media $binary) -PathType Leaf)) { throw "$binary is missing." }
}
$files += @(Get-ChildItem -LiteralPath $media -File | ForEach-Object { 'media/' + $_.Name })
$work = Join-Path $project ('target\installer-' + $Version)
New-Item -ItemType Directory -Path $work -Force | Out-Null
$payload = Join-Path $work 'payload.rs'
$entries = foreach ($name in $files) {
    if ($name -notmatch '^[a-zA-Z0-9._+/-]+$') { throw "Unsupported filename: $name" }
    $path = (Resolve-Path -LiteralPath (Join-Path $package $name)).Path.Replace('\','/')
    $quoted = ConvertTo-Json -InputObject $path -Compress
    '    ("' + $name + '", include_bytes!(' + $quoted + ')),'
}
@('&[') + $entries + @(']') | Set-Content -LiteralPath $payload -Encoding utf8NoBOM
$env:GLYPH_DESK_INSTALL_VERSION = $Version
$env:GLYPH_DESK_INSTALL_PAYLOAD = $payload
$resource = Join-Path $work 'setup.res'
Push-Location $project
try {
    & $Rc /nologo /fo $resource res\app.rc
    if ($LASTEXITCODE -ne 0) { throw 'Resource compiler failed.' }
    $output = Join-Path (Split-Path -Parent $package) "GlyphDesk-$Version-Setup.exe"
    & $Rustc --edition=2024 -C opt-level=2 -C strip=symbols -C target-feature=+crt-static -C "link-arg=$resource" -o $output (Join-Path $PSScriptRoot 'setup.rs')
    if ($LASTEXITCODE -ne 0) { throw 'Installer compilation failed.' }
    Write-Output $output
} finally {
    Pop-Location
}
