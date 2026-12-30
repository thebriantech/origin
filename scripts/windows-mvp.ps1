# Build a local Windows test folder using the developer's existing runtime and model pack.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Destination,
    [Parameter(Mandatory)][string]$Model,
    [Parameter(Mandatory)][string]$Runtime,
    [string]$MpvLibrary = $env:ORIGIN_MPV_LIBRARY,
    [string]$Clap,
    [string]$Language,
    [string]$Whisper,
    [string]$WhisperModel,
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$repo = Split-Path -Parent $PSScriptRoot
$dst = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
if (Test-Path -LiteralPath $dst) { throw "Choose a new folder for the test build." }
if (!$MpvLibrary) { throw "Specify -MpvLibrary with the path to a trusted x64 libmpv-2.dll." }
$files = [ordered]@{
    'origin-cli.exe' = Join-Path $repo 'target/release/origin.exe'
    'Origin.exe' = Join-Path $repo 'target/release/origin-desktop.exe'
    'ffmpeg.exe' = (Get-Command ffmpeg.exe -CommandType Application | Select-Object -First 1).Source
    'libmpv-2.dll' = $MpvLibrary
    'ffprobe.exe' = (Get-Command ffprobe.exe -CommandType Application | Select-Object -First 1).Source
    'ORT-LICENSE' = Join-Path $Runtime '../LICENSE'
    'ORT-ThirdPartyNotices.txt' = Join-Path $Runtime '../ThirdPartyNotices.txt'
    'onnxruntime.dll' = Join-Path $Runtime 'onnxruntime.dll'
    'onnxruntime_providers_shared.dll' = Join-Path $Runtime 'onnxruntime_providers_shared.dll'
    'siglip2/tokenizer.json' = Join-Path $Model 'tokenizer.json'
    'siglip2/onnx/vision_model_quantized.onnx' = Join-Path $Model 'onnx/vision_model_quantized.onnx'
    'siglip2/onnx/text_model_quantized.onnx' = Join-Path $Model 'onnx/text_model_quantized.onnx'
}
if ($Clap) {
    foreach ($name in 'tokenizer.json','onnx/audio_model.onnx','onnx/text_model.onnx') {
        $files["clap/$name"] = Join-Path $Clap $name
    }
}
if ($Language) {
    foreach ($name in 'tokenizer.json','2_Dense/model.safetensors','onnx/model_quint8_avx2.onnx') {
        $files["multilingual/$name"] = Join-Path $Language $name
    }
}
if ($Whisper -or $WhisperModel) {
    if (!$Whisper -or !$WhisperModel) { throw 'Supply both the whisper-cli folder and a multilingual ggml-tiny.bin.' }
    $files['whisper/whisper-cli.exe'] = Join-Path $Whisper 'whisper-cli.exe'
    $files['whisper/ggml-tiny.bin'] = $WhisperModel
    foreach ($dll in Get-ChildItem -LiteralPath $Whisper -Filter '*.dll' -File) {
        if ($dll.Name -match '^(whisper|ggml.*)\.dll$') {
            $files["whisper/$($dll.Name)"] = $dll.FullName
        }
    }
}
if (!$SkipBuild) {
    cargo build --manifest-path (Join-Path $repo 'Cargo.toml') --locked --release -p origin-desktop -p origin-cli
    if ($LASTEXITCODE -ne 0) { throw 'Rust build failed' }
}
foreach ($file in $files.Values) {
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing file $file" }
}
New-Item -ItemType Directory -Path $dst | Out-Null
foreach ($item in $files.GetEnumerator()) {
    $target = Join-Path $dst $item.Key
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $target) | Out-Null
    Copy-Item -LiteralPath $item.Value -Destination $target
}
$bin = Split-Path $files['ffmpeg.exe'] -Parent
foreach ($notice in @('ffmpeg-LICENSE','ffmpeg-README.txt')) {
    $source = Join-Path $bin $notice
    if (Test-Path -LiteralPath $source) { Copy-Item -LiteralPath $source -Destination $dst }
}
Get-Item -LiteralPath (Join-Path $dst 'Origin.exe')
