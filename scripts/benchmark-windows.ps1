# Place this script next to origin-bench.exe. Point -Runtime at a local desktop pack.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Source,
    [ValidateSet('Catalog','Preview','Full')][string]$Mode = 'Catalog',
    [string]$Runtime = (Join-Path $PSScriptRoot '../Origin-MVP'),
    [string]$Binary = (Join-Path $PSScriptRoot 'origin-bench.exe'),
    [string]$Results = $PSScriptRoot,
    [ValidateRange(1,8)][int]$Workers = 2,
    [switch]$Vietnamese
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $Source).ProviderPath
$pack = (Resolve-Path -LiteralPath $Runtime).ProviderPath
$exe = (Resolve-Path -LiteralPath $Binary).ProviderPath
$folder = (Resolve-Path -LiteralPath $Results).ProviderPath
$run = Join-Path $folder ("run-{0}-{1}" -f $Mode, (Get-Date -Format 'yyyyMMdd-HHmmss-fff'))
$parameters = @('index', $root, '--out', $run, '--workers', "$Workers")
$oldRuntime = $env:ORT_DYLIB_PATH
$oldPath = $env:PATH
try {
    $env:PATH = "$pack;$oldPath"
    if ($Mode -ne 'Catalog') {
        $env:ORT_DYLIB_PATH = Join-Path $pack 'onnxruntime.dll'
        $parameters += @('--vision-dir', (Join-Path $pack 'siglip2'))
    }
    if ($Mode -eq 'Full') {
        $parameters += @('--scenes', '--clap-dir', (Join-Path $pack 'clap'))
    }
    & $exe @parameters
    if ($LASTEXITCODE -ne 0) { throw "Indexing failed. Check any partial results under $run" }
    $report = Join-Path $run 'report.html'
    $parameters = @('report', $run, '--out', $report)
    if ($Vietnamese) { $parameters += '--vi' }
    & $exe @parameters
    if ($LASTEXITCODE -ne 0) { throw 'Report generation failed' }
    Get-Item -LiteralPath $report
} finally {
    $env:ORT_DYLIB_PATH = $oldRuntime
    $env:PATH = $oldPath
}
