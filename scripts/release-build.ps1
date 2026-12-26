# Release builds without the builder's folders in the exe; dot-sourced by build.ps1 and
# package-release.ps1.
#
# rustc writes the path of every source file that can panic into the exe, so a plain
# build publishes the builder's user folder (<user>\.cargo\registry\...). Both scripts
# use the same flags because a build with other flags recompiles every dependency.

# Whether cargo's arguments ask for the release profile, in any of its spellings.
function Test-ReleaseArgs([string[]]$CargoArgs) {
    $line = " $($CargoArgs -join ' ') "
    return $line -cmatch ' (--release|-r|--profile[ =]release) '
}

# The compiler flags already set, plus those that replace local folders with neutral
# names, separated by 0x1f, which unlike RUSTFLAGS' spaces allows spaces in a path.
function Get-ReleaseRustFlags {
    $repoRoot = Split-Path $PSScriptRoot
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
    # cargo reads the encoded form first, and then ignores RUSTFLAGS.
    $flags = if ($env:CARGO_ENCODED_RUSTFLAGS) { $env:CARGO_ENCODED_RUSTFLAGS -split [char]0x1f }
             else { "$env:RUSTFLAGS" -split ' ' }
    $flags = @($flags) + "--remap-path-prefix=$repoRoot=app" + "--remap-path-prefix=$cargoHome=cargo"
    return ($flags | Where-Object { $_ }) -join [char]0x1f
}

# Runs cargo with those flags, and leaves the caller's environment as it was. The exit
# status is in $LASTEXITCODE. NDEBUG is for the C code some dependencies bundle: its
# assert() stores the source path too, where rustc's flags do not reach.
function Invoke-ReleaseCargo([string[]]$CargoArgs) {
    $before = $env:CARGO_ENCODED_RUSTFLAGS, $env:CFLAGS
    try {
        $env:CARGO_ENCODED_RUSTFLAGS = Get-ReleaseRustFlags
        $env:CFLAGS = "$env:CFLAGS -DNDEBUG".Trim()
        & cargo @CargoArgs
    }
    finally { $env:CARGO_ENCODED_RUSTFLAGS, $env:CFLAGS = $before }
}

# Whether a file holds the path of the user folder, as UTF-8 or UTF-16 text.
function Test-HasUserFolder([string]$Path) {
    $latin1 = [Text.Encoding]::GetEncoding(28591) # one character per byte
    $content = $latin1.GetString([IO.File]::ReadAllBytes((Resolve-Path $Path).Path))
    foreach ($folder in $env:USERPROFILE, $env:USERPROFILE.Replace("\", "/")) {
        foreach ($encoding in [Text.Encoding]::UTF8, [Text.Encoding]::Unicode) {
            $bytes = $latin1.GetString($encoding.GetBytes($folder))
            if ($content.IndexOf($bytes, [StringComparison]::OrdinalIgnoreCase) -ge 0) { return $true }
        }
    }
    return $false
}
