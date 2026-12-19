<#
.SYNOPSIS
    Runs a build or test command with MSVC x64 developer environment, Windows SDK UCRT, and Cargo on PATH.
.EXAMPLE
    .\scripts\with-msvc.ps1 cargo test --manifest-path src-tauri\Cargo.toml
#>
$ErrorActionPreference = "Stop"

if ($args.Count -eq 0) {
    throw "Usage: .\scripts\with-msvc.ps1 <command> [args...]"
}

$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if ((Test-Path $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
    $env:PATH = "$cargoBin;$env:PATH"
}

if (-not (Get-Command link.exe -ErrorAction SilentlyContinue) -or -not $env:LIB) {
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    $vcvars = $null
    if (Test-Path $vswhere) {
        $installPaths = & $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        foreach ($p in $installPaths) {
            $candidate = Join-Path $p "VC\Auxiliary\Build\vcvars64.bat"
            if (Test-Path $candidate) {
                $vcvars = $candidate
                break
            }
        }
    }
    if (-not $vcvars) {
        throw "Could not find MSVC vcvars64.bat. Install Visual Studio Build Tools with C++ desktop workload."
    }

    $envDump = cmd /c "call `"$vcvars`" >nul 2>&1 && set"
    foreach ($line in $envDump) {
        $idx = $line.IndexOf('=')
        if ($idx -gt 0) {
            $k = $line.Substring(0, $idx)
            $v = $line.Substring($idx + 1)
            [System.Environment]::SetEnvironmentVariable($k, $v, "Process")
        }
    }
    if ((Test-Path $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
        $env:PATH = "$cargoBin;$env:PATH"
    }
}

# Ensure Windows SDK UCRT paths are present in LIB and INCLUDE (handles newer SDKs paired with VS 2019 Build Tools)
$sdkDir = if ($env:WindowsSdkDir) { $env:WindowsSdkDir.TrimEnd('\') } else { "${env:ProgramFiles(x86)}\Windows Kits\10" }
$sdkVer = if ($env:WindowsSDKVersion) { $env:WindowsSDKVersion.TrimEnd('\') } else { $null }
if (-not $sdkVer -and (Test-Path "$sdkDir\Lib")) {
    $sdkVer = (Get-ChildItem "$sdkDir\Lib" -Directory | Sort-Object Name -Descending | Select-Object -First 1).Name
}
if ($sdkVer) {
    $ucrtLib = "$sdkDir\Lib\$sdkVer\ucrt\x64"
    if ((Test-Path $ucrtLib) -and ($env:LIB -notlike "*$ucrtLib*")) {
        $env:LIB = "$env:LIB;$ucrtLib"
    }
    $umLib = "$sdkDir\Lib\$sdkVer\um\x64"
    if ((Test-Path $umLib) -and ($env:LIB -notlike "*$umLib*")) {
        $env:LIB = "$env:LIB;$umLib"
    }
    foreach ($sub in @("ucrt", "shared", "um", "winrt")) {
        $inc = "$sdkDir\Include\$sdkVer\$sub"
        if ((Test-Path $inc) -and ($env:INCLUDE -notlike "*$inc*")) {
            $env:INCLUDE = "$env:INCLUDE;$inc"
        }
    }
}

$exe = $args[0]
$rest = if ($args.Count -gt 1) { $args[1..($args.Count - 1)] } else { @() }
& $exe @rest
exit $LASTEXITCODE
