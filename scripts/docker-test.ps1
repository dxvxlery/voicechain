param(
    [string]$Image = "rust:1-slim-bookworm"
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

docker run --rm --memory 4g `
    -v "${root}:/work" -w /work `
    -v voicechain-cargo:/usr/local/cargo/registry `
    -v voicechain-target:/target `
    -e CARGO_TARGET_DIR=/target `
    $Image `
    sh -c "cargo test -p voicechain-dsp && cargo test -p voicechain-dsp --release -- --nocapture --include-ignored"
