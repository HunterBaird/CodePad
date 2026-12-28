param([string]$Output = 'dist', [switch]$RequireInstaller)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $projectRoot
try {
    $artifacts = cargo build --locked --release -p codepad-desktop --message-format=json-render-diagnostics
    if ($LASTEXITCODE -ne 0) { throw "Build failed (exit $LASTEXITCODE)." }
    $executable = $artifacts | ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'codepad-desktop' -and $_.executable } |
        Select-Object -ExpandProperty executable -Last 1
    if (-not $executable -or -not (Test-Path -LiteralPath $executable -PathType Leaf)) {
        throw 'Cargo did not report a CodePad executable.'
    }
    $version = (Get-Item -LiteralPath $executable).VersionInfo.ProductVersion
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Missing or invalid CodePad product version.' }
    $reader = [System.IO.BinaryReader]::new([System.IO.File]::OpenRead($executable))
    try {
        $reader.BaseStream.Position = 0x3c
        $reader.BaseStream.Position = $reader.ReadUInt32() + 4
        $architecture = switch ($reader.ReadUInt16()) {
            34404 { 'x64' }
            43620 { 'arm64' }
            default { throw 'Unsupported Windows executable architecture.' }
        }
    } finally {
        $reader.Dispose()
    }

    $stage = Join-Path ([System.IO.Path]::GetTempPath()) ("codepad-" + [guid]::NewGuid())
    New-Item -ItemType Directory -Path $stage | Out-Null
    try {
        Copy-Item -LiteralPath $executable -Destination (Join-Path $stage 'CodePad.exe')
        Copy-Item -LiteralPath (Join-Path $projectRoot 'packaging\windows\README.md') -Destination $stage
        Copy-Item -LiteralPath (Join-Path $projectRoot 'LICENSE') -Destination (Join-Path $stage 'LICENSE.txt')
        Copy-Item -LiteralPath (Join-Path $projectRoot 'THIRD-PARTY-NOTICES.txt') -Destination $stage
        New-Item -ItemType Directory -Path $Output -Force | Out-Null
        $Output = (Resolve-Path -LiteralPath $Output).Path
        $archive = Join-Path $Output "CodePad-$version-windows-$architecture-portable.zip"
        Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $archive -Force
    } finally {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
    $packages = @($archive)

    $compiler = @(
        (Get-Command iscc -ErrorAction SilentlyContinue).Source,
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    ) | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
    if ($compiler) {
        if ($architecture -ne 'x64') { throw "The installer script only supports x64, not $architecture." }
        & $compiler /Q "/DAppVersion=$version" "/DSourceExe=$executable" "/DOutputDir=$Output" `
            (Join-Path $projectRoot 'packaging\windows\codepad.iss')
        if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed (exit $LASTEXITCODE)." }
        $packages += Join-Path $Output "CodePad-$version-windows-$architecture-setup.exe"
    } elseif ($RequireInstaller) {
        throw 'Inno Setup 6 (ISCC.exe) was not found.'
    } else {
        Write-Warning 'Inno Setup 6 was not found, so only the portable ZIP was built.'
    }
    foreach ($package in $packages) {
        $hash = (Get-FileHash -LiteralPath $package -Algorithm SHA256).Hash.ToLowerInvariant()
        Write-Output "$hash  $(Split-Path -Leaf $package)"
    }
} finally {
    Pop-Location
}
