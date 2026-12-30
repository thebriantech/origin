# Build a local Windows test folder using the developer's existing runtime and model pack.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Destination,
    [Parameter(Mandatory)][string]$Model,
    [Parameter(Mandatory)][string]$Runtime,
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$repo = Split-Path -Parent $PSScriptRoot
$dst = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
if (Test-Path -LiteralPath $dst) { throw "Choose a new folder for the test build." }
$files = [ordered]@{
    'Origin.exe' = Join-Path $repo 'target/release/origin-desktop.exe'
    'ffmpeg.exe' = (Get-Command ffmpeg.exe -CommandType Application | Select-Object -First 1).Source
    'ffplay.exe' = (Get-Command ffplay.exe -CommandType Application | Select-Object -First 1).Source
    'ffprobe.exe' = (Get-Command ffprobe.exe -CommandType Application | Select-Object -First 1).Source
    'ORT-LICENSE' = Join-Path $Runtime '../LICENSE'
    'ORT-ThirdPartyNotices.txt' = Join-Path $Runtime '../ThirdPartyNotices.txt'
    'onnxruntime.dll' = Join-Path $Runtime 'onnxruntime.dll'
    'onnxruntime_providers_shared.dll' = Join-Path $Runtime 'onnxruntime_providers_shared.dll'
    'siglip2/tokenizer.json' = Join-Path $Model 'tokenizer.json'
    'siglip2/onnx/vision_model_quantized.onnx' = Join-Path $Model 'onnx/vision_model_quantized.onnx'
    'siglip2/onnx/text_model_quantized.onnx' = Join-Path $Model 'onnx/text_model_quantized.onnx'
}
if (!$SkipBuild) {
    cargo build --manifest-path (Join-Path $repo 'Cargo.toml') --locked --release -p origin-desktop
}
foreach ($file in $files.Values) {
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing file $file" }
}
New-Item -ItemType Directory -Path (Join-Path $dst 'siglip2/onnx') | Out-Null
foreach ($item in $files.GetEnumerator()) {
    Copy-Item -LiteralPath $item.Value -Destination (Join-Path $dst $item.Key)
}
$bin = Split-Path $files['ffmpeg.exe'] -Parent
foreach ($notice in @('ffmpeg-LICENSE','ffmpeg-README.txt')) {
    $source = Join-Path $bin $notice
    if (Test-Path -LiteralPath $source) { Copy-Item -LiteralPath $source -Destination $dst }
}
Get-Item -LiteralPath (Join-Path $dst 'Origin.exe')
