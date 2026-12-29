#requires -Version 5.1
# The earlier x64 Wine sample and a local MSVC build have separate identities.
# ASCII keeps the same command and status text on Windows PowerShell and PS7.
[CmdletBinding(PositionalBinding = $false)]
param([string] $ExePath, [switch] $Build)

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$PSNativeCommandUseErrorActionPreference = $false
$checkRelease = $PSBoundParameters.ContainsKey('ExePath')
if (!$checkRelease -and !$Build) {
    Write-Output 'Cliploom M0 Windows self-check (offline)'
    Write-Output '  .\scripts\check-m0-windows.ps1 -Build'
    Write-Output '  .\scripts\check-m0-windows.ps1 -ExePath .\Cliploom.exe'
    Write-Output 'Build needs Windows x64 or ARM64, matching Rust MSVC, SDK and cached crates.'
    Write-Output 'ExePath is only for the earlier x64 GNU sample. Both flags check it first.'
    Write-Output 'No application launch, clipboard access or live desktop tests.'
    exit 0
}

# Ask the local Windows provider for the guest processor architecture. The
# shell and its PROCESSOR_ARCHITECTURE can both be emulated on Windows ARM.
function Get-CliploomWindowsArchitecture {
    try {
        $cpus = @(Get-CimInstance -Query 'SELECT Architecture FROM Win32_Processor' -ErrorAction Stop |
            ForEach-Object { [int]$_.Architecture } | Sort-Object -Unique)
        if ($cpus.Count -eq 1) {
            if ($cpus[0] -eq 9) { return 'x64' }
            if ($cpus[0] -eq 12) { return 'ARM64' }
        }
    } catch { }
    return 'unknown'
}

function Get-CliploomRustHost([string[]] $Compiler) {
    $lines = @($Compiler | Where-Object { $_ -cmatch '^host:' })
    if ($lines.Count -eq 1 -and $lines[0] -cmatch '^host: ((?:aarch64|x86_64)-pc-windows-msvc)$') {
        return $Matches[1]
    }
    return 'unsupported'
}

function Test-CliploomNativeTarget([string] $OSArch, [string] $RustHost) {
    return ($OSArch -eq 'x64' -and $RustHost -ceq 'x86_64-pc-windows-msvc') -or
           ($OSArch -eq 'ARM64' -and $RustHost -ceq 'aarch64-pc-windows-msvc')
}

$releaseHash = '3eb0d7b6e912d4afdda25a9835abb2057eb1a27ddac954fa4df5f4df79e65222'
$stage = 'environment'
$exitCode = 1
try {
    $os = [Environment]::OSVersion
    if ($os.Platform -eq [PlatformID]::Win32NT) {
        $arch = Get-CliploomWindowsArchitecture
    } else {
        $arch = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    }
    Write-Output "Cliploom M0 | OS=$($os.Platform) $($os.Version) | OS-arch=$arch"

    $stage = 'source-package-files'
    $root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
    $pack = Join-Path $PSScriptRoot 'package-windows.ps1'
    $localExe = Join-Path $root 'dist/windows/Cliploom-local-msvc.exe'
    foreach ($item in @($pack, (Join-Path $root 'Cargo.toml'), (Join-Path $root 'packaging/windows/Cliploom.ico'))) {
        if (![IO.File]::Exists($item)) { throw 'missing' }
    }

    if ($checkRelease) {
        $stage = 'local-release-exe'
        if ($ExePath -match '^[\\/]{2}|::|://' -or [IO.Path]::GetExtension($ExePath) -ne '.exe') {
            throw 'local file required'
        }
        $file = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($ExePath)
        if ($file -match '^[\\/]{2}' -or [IO.DriveInfo]::new([IO.Path]::GetPathRoot($file)).DriveType -eq 'Network') {
            throw 'local file required'
        }
        # Keep a read-only share across the digest and the static PE checks.
        $handle = [IO.File]::OpenRead($file)
        try {
            $hash = (Get-FileHash -InputStream $handle -Algorithm SHA256).Hash.ToLowerInvariant()
            Write-Output "release SHA-256=$hash"
            $stage = 'release-SHA-256'
            if ($hash -cne $releaseHash) { throw 'mismatch' }
            $stage = 'release-PE-resources-imports'
            & $pack -VerifyOnly -Target x86_64-pc-windows-gnu -OutputPath $file *> $null
            Write-Output 'PASS earlier sample x64 GNU | static digest, GUI, version, icon and DLL imports only'
        } finally { $handle.Dispose() }
    }

    if ($Build) {
        $stage = 'Windows-MSVC-toolchain'
        if ($os.Platform -ne [PlatformID]::Win32NT) { throw 'Windows required' }
        if ($checkRelease -and $file -eq $localExe) {
            $stage = 'release-and-local-output-must-differ'
            throw 'same file'
        }
        $oldInstall = $env:RUSTUP_AUTO_INSTALL
        $oldOffline = $env:CARGO_NET_OFFLINE
        $oldDesktop = $env:CLIPLOOM_DISPOSABLE_DESKTOP
        Push-Location -LiteralPath $root
        try {
            $env:RUSTUP_AUTO_INSTALL = '0'
            $env:CARGO_NET_OFFLINE = 'true'
            $env:CLIPLOOM_DISPOSABLE_DESKTOP = $null
            $compiler = & rustc.exe -vV 2>$null
            if ($LASTEXITCODE -ne 0) { throw 'toolchain' }
            $msvc = Get-CliploomRustHost $compiler
            Write-Output "Rust-host=$msvc | OS-arch=$arch"
            $stage = 'Windows-native-architecture-unavailable'
            if ($arch -eq 'unknown') { throw 'architecture' }
            $stage = 'native-MSVC-required-no-emulation-or-cross-builds'
            if (!(Test-CliploomNativeTarget $arch $msvc)) { throw 'architecture' }

            # Only libtest harnesses, including offscreen CPUI frames.
            # Never run desktop harnesses or rely on exit code alone.
            $stage = 'offline-logic-tests-or-cached-dependencies'
            $suites = @('capture', 'cpui_isolation', 'history', 'keyboard', 'lifecycle', 'runtime', 'submission')
            $testArgs = @('test', '--locked', '--offline', '--target', $msvc, '--target-dir', '.stage/windows',
                '--quiet', '--color', 'never', '--lib', '--bin', 'cliploom')
            foreach ($suite in $suites) { $testArgs += @('--test', $suite) }
            $testArgs += @('--', '--color', 'never',
                '--skip', 'platform::windows::clipboard::tests::isolated_windows_roundtrip',
                '--skip', 'platform::windows::delivery::isolated_receiver')
            $counts = @(& cargo.exe @testArgs 2>$null | ForEach-Object {
                if ($_ -cmatch '^test result: ok\. ([0-9]+) passed; 0 failed;') { [int]$Matches[1] }
            })
            if ($LASTEXITCODE -ne 0 -or $counts.Count -ne ($suites.Count + 2) -or $counts -contains 0) {
                throw 'tests'
            }
            $passed = ($counts | Measure-Object -Sum).Sum
            Write-Output "PASS local synthetic tests | $passed passed | lib, bin, $($suites -join ', ')"

            $stage = 'offline-MSVC-package-and-verification'
            & $pack -Offline -Target $msvc -OutputPath $localExe *> $null
            & $pack -VerifyOnly -Target $msvc -OutputPath $localExe *> $null
            $hash = (Get-FileHash -LiteralPath $localExe -Algorithm SHA256).Hash.ToLowerInvariant()
            Write-Output "local $arch MSVC SHA-256=$hash"
            Write-Output 'PASS local unsigned build | GUI, version, icon and DLL imports'
        } finally {
            $env:RUSTUP_AUTO_INSTALL = $oldInstall
            $env:CARGO_NET_OFFLINE = $oldOffline
            $env:CLIPLOOM_DISPOSABLE_DESKTOP = $oldDesktop
            Pop-Location
        }
    }
    $exitCode = 0
} catch {
    # Only the named phase may leave this process. Discard native diagnostics.
    Write-Output "FAIL stage=$stage"
}
Write-Output 'PENDING device checks | clipboard privacy, permissions, focus, actual insertion, lock and performance'
exit $exitCode
