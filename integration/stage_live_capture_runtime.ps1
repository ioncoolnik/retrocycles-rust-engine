# Stage original runtime data beside a loose Win32 diagnostic executable.
param(
    [string]$Executable = 'artifacts/live-capture/Retrocycles-phase3b5.exe',
    [string]$Runtime = 'upstream/runtime',
    [switch]$VerifyOnly
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$exe = (Resolve-Path (Join-Path $root $Executable)).Path
$source = (Resolve-Path (Join-Path $root $Runtime)).Path
$destination = Split-Path $exe
$required = @('language/languages.txt', 'language/british.txt',
    'language/american.txt', 'language/english_base.txt', 'config/settings.cfg')
foreach ($relative in $required) {
    if (-not (Test-Path -LiteralPath (Join-Path $source $relative) -PathType Leaf)) {
        throw "Required upstream runtime file missing: $relative"
    }
}
foreach ($name in @('config', 'doc', 'language', 'models', 'resource', 'sound', 'textures')) {
    $from = Join-Path $source $name
    if (-not (Test-Path -LiteralPath $from -PathType Container)) { continue }
    $to = Join-Path $destination $name
    if (-not (Test-Path -LiteralPath $to)) {
        if ($VerifyOnly) { throw "Runtime directory not staged: $name" }
        Copy-Item -LiteralPath $from -Destination $to -Recurse
    }
    foreach ($file in Get-ChildItem -LiteralPath $from -File -Recurse) {
        $relative = $file.FullName.Substring($from.Length).TrimStart('\', '/')
        $target = Join-Path $to $relative
        if (-not (Test-Path -LiteralPath $target -PathType Leaf)) { throw "Staged file missing: $name/$relative" }
        $expected = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
        $actual = (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash
        if ($expected -ne $actual) { throw "Staged file differs from upstream: $name/$relative" }
    }
}
$languages = Get-Content -LiteralPath (Join-Path $destination 'language/languages.txt')
foreach ($name in @('british.txt', 'american.txt')) {
    if ($languages -notcontains "include $name") { throw "languages.txt does not include $name" }
}
foreach ($entry in @(@('british.txt','British English'), @('american.txt','American English'))) {
    $text = Get-Content -LiteralPath (Join-Path $destination "language/$($entry[0])")
    if ($text -notcontains "language $($entry[1])" -or $text -notcontains 'include english_base.txt') {
        throw "Language registration/include invalid: $($entry[0])"
    }
}
Write-Output "Runtime staged and verified beside $exe"
