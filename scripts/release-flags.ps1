# Compiler flags for release builds, dot-sourced by build.ps1 and package-release.ps1.
#
# rustc writes the path of every source file that can panic into the exe, so a plain
# build publishes the builder's user folder (<user>\.cargo\registry\...). These flags
# replace the local folders with neutral names. Both scripts share them because a build
# with other flags recompiles every dependency.

$repoRoot = Split-Path $PSScriptRoot
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }

# Unlike RUSTFLAGS, this form (separated by 0x1f) allows spaces in a path.
$env:CARGO_ENCODED_RUSTFLAGS = @(
    "--remap-path-prefix=$repoRoot=app",
    "--remap-path-prefix=$cargoHome=cargo"
) -join [char]0x1f
