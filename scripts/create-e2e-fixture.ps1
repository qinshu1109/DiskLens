param(
    [string]$Name = 'DiskLens-E2E-Functional-Gaps'
)

$ErrorActionPreference = 'Stop'

if (-not $Name.StartsWith('DiskLens-E2E-', [StringComparison]::Ordinal)) {
    throw 'Fixture name must start with DiskLens-E2E-.'
}

$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$fixtureRoot = [IO.Path]::GetFullPath((Join-Path $tempRoot $Name))
if (-not $fixtureRoot.StartsWith("$tempRoot\DiskLens-E2E-", [StringComparison]::OrdinalIgnoreCase)) {
    throw "Refusing to create fixture outside the guarded temp prefix: $fixtureRoot"
}

if (Test-Path -LiteralPath $fixtureRoot) {
    Remove-Item -LiteralPath $fixtureRoot -Recurse -Force
}

$directories = @(
    'cache\browser',
    'cache\logs',
    'documents',
    'app'
)
foreach ($relative in $directories) {
    [IO.Directory]::CreateDirectory((Join-Path $fixtureRoot $relative)) | Out-Null
}

$files = [ordered]@{
    'cache\browser\a.cache' = [byte[]](1..64)
    'cache\browser\b.tmp'   = [byte[]](1..48)
    'cache\logs\app.log'    = [byte[]](1..32)
    'documents\report.docx' = [byte[]](1..80)
    'documents\photo.jpg'   = [byte[]](1..96)
    'app\config.json'       = [Text.Encoding]::UTF8.GetBytes('{"fixture":true}')
    'app\data.db'           = [byte[]](1..72)
    'loose-file.txt'         = [Text.Encoding]::UTF8.GetBytes('DiskLens E2E fixture')
}
foreach ($item in $files.GetEnumerator()) {
    [IO.File]::WriteAllBytes((Join-Path $fixtureRoot $item.Key), $item.Value)
}

[ordered]@{
    root = $fixtureRoot
    directories = $directories.Count + 1
    files = $files.Count
    total_bytes = ($files.Values | ForEach-Object Length | Measure-Object -Sum).Sum
} | ConvertTo-Json -Compress
