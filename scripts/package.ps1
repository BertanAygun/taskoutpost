param(
    [Parameter(Mandatory)]
    [ValidateSet('linux-x64', 'windows-x64')]
    [string] $Platform
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$extension = if ($Platform -eq 'windows-x64') { '.exe' } else { '' }
$executable = Join-Path $root "server\target\release\taskoutpost$extension"
if (-not (Test-Path -LiteralPath $executable)) {
    throw 'Build the release executable with bundled-ui before packaging.'
}
$version = (Get-Content -LiteralPath (Join-Path $root 'package.json') -Raw | ConvertFrom-Json).version
$actual = & $executable --version
if ($LASTEXITCODE -ne 0 -or $actual -ne "taskoutpost $version") {
    throw 'Executable and web package versions do not match.'
}
if ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -ne "v$version") {
    throw 'Release tag must match the application version.'
}
$output = Join-Path $root 'artifacts'
New-Item -ItemType Directory -Force -Path $output | Out-Null
$staging = Join-Path $output ("staging-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $staging | Out-Null
try {
    Copy-Item -LiteralPath $executable -Destination $staging
    Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination $staging
    Copy-Item -LiteralPath (Join-Path $root 'docs\deployment.md') -Destination (Join-Path $staging 'README.md')
    Copy-Item -LiteralPath (Join-Path $root 'config\config.example.json'), (Join-Path $root 'config\config.local.example.json') -Destination $staging
    if ($Platform -eq 'windows-x64') {
        Compress-Archive -Path (Join-Path $staging '*') -DestinationPath (Join-Path $output "taskoutpost-$Platform.zip") -Force
    } else {
        & chmod +x (Join-Path $staging 'taskoutpost')
        if ($LASTEXITCODE -ne 0) { throw 'Cannot set executable permission.' }
        & tar -czf (Join-Path $output "taskoutpost-$Platform.tar.gz") -C $staging .
        if ($LASTEXITCODE -ne 0) { throw 'Archive creation failed.' }
    }
} finally {
    Remove-Item -LiteralPath $staging -Recurse -Force
}
