#requires -Version 5.1
<#
.SYNOPSIS
Build and inspect one unsigned Cliploom GUI executable. Never launches the app.
.EXAMPLE
./scripts/package-windows.ps1
.EXAMPLE
./scripts/package-windows.ps1 -Target x86_64-pc-windows-gnu -Offline
.EXAMPLE
./scripts/package-windows.ps1 -VerifyOnly -OutputPath dist/windows/Cliploom.exe
.NOTES
Use an installed Rust Windows toolchain. MSVC accepts the generated .res
directly. MinGW uses its existing windres. Verification only needs PowerShell,
the project manifest and the executable. If packaging/windows/Cliploom.ico
is present, its image group and every frame must also match the executable.
Verification requires no network or build tools.
This checks static and delay-load imports, not runtime LoadLibrary calls.
#>
[CmdletBinding()]
param(
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc', 'x86_64-pc-windows-gnu')]
    [string] $Target,
    [string] $OutputPath = 'dist/windows/Cliploom.exe',
    [switch] $VerifyOnly,
    [switch] $Offline
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$project = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$manifest = [IO.File]::ReadAllText((Join-Path $project 'Cargo.toml'))
$match = [regex]::Match($manifest, '(?ms)^\[package\]\s+[^\[]*?^version\s*=\s*"(\d+\.\d+\.\d+(?:[-+][0-9a-zA-Z.+-]+)?)"')
if (!$match.Success) { throw 'Cannot determine Cliploom package version.' }
$version = $match.Groups[1].Value
$parts = [uint16[]](($version -split '[-+]')[0] -split '\.')
$versionHi = [uint32]$parts[0] * 65536 + $parts[1]
$versionLo = [uint32]$parts[2] * 65536
if (![IO.Path]::IsPathRooted($OutputPath)) { $OutputPath = Join-Path $project $OutputPath }
$OutputPath = [IO.Path]::GetFullPath($OutputPath)
if ([IO.Path]::GetExtension($OutputPath) -ne '.exe') { throw 'OutputPath must be an executable path.' }

# An ICO directory entry references its image by file offset. A Windows
# RT_GROUP_ICON entry references the same image by a 16-bit RT_ICON ID.
function Read-CliploomIcon([string] $Path) {
    if (![IO.File]::Exists($Path)) { return $null }
    $data = [IO.File]::ReadAllBytes($Path)
    if ($data.Length -lt 22 -or [BitConverter]::ToUInt32($data, 0) -ne 65536) {
        throw 'Invalid ICO header.'
    }
    $images = [BitConverter]::ToUInt16($data, 4)
    $directoryEnd = 6 + 16 * $images
    if (!$images -or $images -gt 64 -or $directoryEnd -gt $data.Length) {
        throw 'Invalid ICO directory.'
    }
    $group = [IO.MemoryStream]::new()
    $output = [IO.BinaryWriter]::new($group)
    $frames = [Collections.Generic.List[byte[]]]::new()
    try {
        $output.Write($data, 0, 6)
        for ($i = 0; $i -lt $images; $i++) {
            $entry = 6 + 16 * $i
            $length = [long][BitConverter]::ToUInt32($data, $entry + 8)
            $offset = [long][BitConverter]::ToUInt32($data, $entry + 12)
            if ($offset -lt $directoryEnd -or $length -lt 24 -or $length -gt 2MB -or
                $offset + $length -gt $data.Length -or $data[$entry + 3] -ne 0) {
                throw 'Invalid ICO image bounds.'
            }
            $signature = [BitConverter]::ToUInt32($data, $offset)
            $png = $signature -eq 0x474e5089 -and [BitConverter]::ToUInt32($data, $offset + 4) -eq 0x0a1a0a0d
            if (!$png -and $signature -notin 40, 52, 56, 108, 124) { throw 'Expected a PNG or DIB icon.' }
            $image = [byte[]]::new($length)
            [Array]::Copy($data, $offset, $image, 0, $length)
            $frames.Add($image)
            $output.Write($data, $entry, 12)
            $output.Write([uint16]($i + 1))
        }
        return @{ Group = $group.ToArray(); Frames = $frames }
    }
    finally { $output.Dispose() }
}
$icon = Read-CliploomIcon (Join-Path $project 'packaging/windows/Cliploom.ico')

# Emit standard Win32 resources without relying on rc.exe or an SDK path.
# A version block has a byte length, value length, type and UTF-16 key. Values
# and child blocks are DWORD aligned. All sizes are little endian.
function New-CliploomResources([string] $Path) {
    $stream = [IO.MemoryStream]::new()
    $writer = [IO.BinaryWriter]::new($stream)
    function Align-Block {
        while ($stream.Position % 4) { $writer.Write([byte]0) }
    }
    function Start-Block([string] $Key, [uint16] $Length, [uint16] $Kind) {
        Align-Block
        $begin = $stream.Position
        $writer.Write([uint16]0)
        $writer.Write($Length)
        $writer.Write($Kind)
        $writer.Write([Text.Encoding]::Unicode.GetBytes($Key + [char]0))
        Align-Block
        return $begin
    }
    function Complete-Block([long] $Begin) {
        $end = $stream.Position
        $stream.Position = $Begin
        $writer.Write([uint16]($end - $Begin))
        $stream.Position = $end
    }
    function Write-ResourceHeader([int] $Type, [int] $Name, [int] $Flags, [int] $Language, [int] $DataSize = 0) {
        Align-Block
        $writer.Write($DataSize)
        $writer.Write(32)
        foreach ($word in 65535, $Type, 65535, $Name, 0, 0, $Flags, $Language, 0, 0, 0, 0) {
            $writer.Write([uint16]$word)
        }
    }
    try {
        Write-ResourceHeader 0 0 0 0
        Write-ResourceHeader 16 1 48 0x409
        $root = Start-Block 'VS_VERSION_INFO' 52 0
        $prerelease = if ($version.Contains('-')) { 2 } else { 0 }
        $writer.Write([uint32]4277077181) # VS_FFI_SIGNATURE 0xFEEF04BD
        foreach ($field in 65536, $versionHi, $versionLo, $versionHi, $versionLo, 63, $prerelease, 0x40004, 1, 0, 0, 0) {
            $writer.Write([uint32]$field)
        }
        $strings = Start-Block 'StringFileInfo' 0 1
        $table = Start-Block '040904B0' 0 1
        $fields = [ordered]@{
            FileDescription = 'Cliploom'; ProductName = 'Cliploom'; InternalName = 'cliploom'
            OriginalFilename = 'Cliploom.exe'; FileVersion = $version; ProductVersion = $version
        }
        foreach ($field in $fields.GetEnumerator()) {
            $text = $field.Value + [char]0
            $start = Start-Block $field.Key $text.Length 1
            $writer.Write([Text.Encoding]::Unicode.GetBytes($text))
            Complete-Block $start
        }
        Complete-Block $table
        Complete-Block $strings
        $variables = Start-Block 'VarFileInfo' 0 1
        $translation = Start-Block 'Translation' 4 0
        $writer.Write(0x04b00409)
        Complete-Block $translation
        Complete-Block $variables
        Complete-Block $root
        $stream.Position = 32
        $writer.Write([uint32]($stream.Length - $root))
        $stream.Position = $stream.Length
        if ($icon) {
            for ($i = 0; $i -lt $icon.Frames.Count; $i++) {
                $image = $icon.Frames[$i]
                Write-ResourceHeader 3 ($i + 1) 0x1030 0x409 $image.Length
                $writer.Write($image)
            }
            Write-ResourceHeader 14 1 0x1030 0x409 $icon.Group.Length
            $writer.Write($icon.Group)
        }
        Align-Block
        [IO.File]::WriteAllBytes($Path, $stream.ToArray())
    }
    finally { $writer.Dispose() }
}

function Test-CliploomExecutable([string] $Path) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    function Read-Word([long] $Offset) { [BitConverter]::ToUInt16($bytes, $Offset) }
    function Read-Dword([long] $Offset) { [long][BitConverter]::ToUInt32($bytes, $Offset) }
    if ((Read-Word 0) -ne 0x5a4d) { throw 'Missing DOS header.' }
    $pe = Read-Dword 60
    if ((Read-Dword $pe) -ne 0x4550) { throw 'Missing PE signature.' }
    $machine = Read-Word ($pe + 4)
    $arch = switch ($machine) {
        0x8664 { 'x86_64' }
        0xaa64 { 'aarch64' }
        default { throw 'Expected an x64 or ARM64 executable.' }
    }
    if ($Target -and !$Target.StartsWith("$arch-")) { throw "Architecture mismatch. Found $arch." }
    $count = Read-Word ($pe + 6)
    $size = Read-Word ($pe + 20)
    $flags = Read-Word ($pe + 22)
    $opt = $pe + 24
    if (($flags -band 0x2002) -ne 2 -or (Read-Word $opt) -ne 0x20b -or
        $count -lt 1 -or $count -gt 96 -or $size -lt 224 -or (Read-Dword ($opt + 108)) -lt 14) {
        throw 'Expected an executable PE32+ image with valid directory tables.'
    }
    if ((Read-Word ($opt + 68)) -ne 2) { throw 'Expected Windows GUI subsystem.' }
    function Resolve-Rva([long] $Rva, [long] $Length) {
        for ($i = 0; $i -lt $count; $i++) {
            $section = $opt + $size + 40 * $i
            $delta = $Rva - (Read-Dword ($section + 12))
            $raw = (Read-Dword ($section + 20)) + $delta
            if ($delta -ge 0 -and $delta + $Length -le (Read-Dword ($section + 16)) -and
                $raw + $Length -le $bytes.Length) { return $raw }
        }
        throw 'PE directory extends outside the file-backed sections.'
    }
    $directory = $opt + 112
    $resourceSize = Read-Dword ($directory + 20)
    $resource = Resolve-Rva (Read-Dword ($directory + 16)) $resourceSize
    function Resolve-ResourceEntry([long] $Node, [int] $Id, [bool] $Branch) {
        if ($Node + 16 -gt $resourceSize) { throw 'Truncated resource directory.' }
        $first = $Node + 16 + 8 * (Read-Word ($resource + $Node + 12))
        $limit = $first + 8 * (Read-Word ($resource + $Node + 14))
        if ($limit -gt $resourceSize) { throw 'Invalid resource directory size.' }
        for ($at = $first; $at -lt $limit; $at += 8) {
            if ((Read-Dword ($resource + $at)) -ne $Id) { continue }
            $offset = Read-Dword ($resource + $at + 4)
            if ($Branch -ne ($offset -ge 2147483648)) { throw 'Invalid resource directory depth.' }
            return ($offset -band 0x7fffffff)
        }
        throw "Required resource entry $Id is missing."
    }
    $typeNode = Resolve-ResourceEntry 0 16 $true
    $nameNode = Resolve-ResourceEntry $typeNode 1 $true
    $leaf = Resolve-ResourceEntry $nameNode 0x409 $false
    if ($leaf + 16 -gt $resourceSize) { throw 'Invalid version resource address.' }
    $infoLength = Read-Dword ($resource + $leaf + 4)
    $info = Resolve-Rva (Read-Dword ($resource + $leaf)) $infoLength
    if ($infoLength -lt 92 -or $infoLength -gt 65535 -or
        (Read-Word $info) -ne $infoLength -or (Read-Word ($info + 2)) -ne 52 -or
        (Read-Dword ($info + 40)) -ne 4277077181 -or
        (Read-Dword ($info + 48)) -ne $versionHi -or (Read-Dword ($info + 52)) -ne $versionLo -or
        (Read-Dword ($info + 56)) -ne $versionHi -or (Read-Dword ($info + 60)) -ne $versionLo) {
        throw 'Invalid fixed version structure or numeric version mismatch.'
    }
    $text = [Text.Encoding]::Unicode.GetString($bytes, $info, $infoLength)
    $expected = [regex]::Escape($version)
    if ($text -cnotmatch 'VS_VERSION_INFO\x00' -or
        $text -cnotmatch 'ProductName\x00{1,2}Cliploom\x00' -or
        $text -cnotmatch "ProductVersion\x00{1,2}$expected\x00" -or
        $text -cnotmatch "FileVersion\x00{1,2}$expected\x00") {
        throw "Missing Cliploom $version version information."
    }
    if ($env:OS -eq 'Windows_NT') {
        $actual = [Diagnostics.FileVersionInfo]::GetVersionInfo($Path)
        if ($actual.ProductName -cne 'Cliploom' -or $actual.ProductVersion -cne $version -or
            $actual.FileVersion -cne $version) { throw 'Windows cannot resolve the expected version resource.' }
    }
    if ($icon) {
        function Compare-IconResource([int] $Type, [int] $Id, [byte[]] $ExpectedData) {
            $branch = Resolve-ResourceEntry 0 $Type $true
            $item = Resolve-ResourceEntry $branch $Id $true
            $entry = Resolve-ResourceEntry $item 0x409 $false
            if ($entry + 16 -gt $resourceSize) { throw 'Invalid icon resource address.' }
            $length = Read-Dword ($resource + $entry + 4)
            $start = Resolve-Rva (Read-Dword ($resource + $entry)) $length
            if ($length -ne $ExpectedData.Length -or
                [Convert]::ToBase64String($bytes, $start, $length) -cne [Convert]::ToBase64String($ExpectedData)) {
                throw "Icon resource $Type/$Id differs from Cliploom.ico."
            }
        }
        Compare-IconResource 14 1 $icon.Group
        for ($i = 0; $i -lt $icon.Frames.Count; $i++) {
            Compare-IconResource 3 ($i + 1) $icon.Frames[$i]
        }
        Write-Host "Verified Cliploom.ico with $($icon.Frames.Count) image(s)."
    }
    # Fail closed on additional imports. In particular, never silently ship an
    # executable requiring the Visual C++ redistributable or MinGW runtime.
    $allowed = @(
        'advapi32', 'bcrypt', 'bcryptprimitives', 'combase', 'comctl32', 'comdlg32',
        'crypt32', 'dwmapi', 'gdi32', 'imm32', 'kernel32', 'kernelbase', 'msvcrt',
        'ntdll', 'ole32', 'oleaut32', 'propsys', 'rpcrt4', 'secur32', 'shell32',
        'shlwapi', 'ucrtbase', 'uiautomationcore', 'user32', 'userenv', 'uxtheme',
        'version', 'winmm', 'ws2_32', 'wtsapi32', 'api-ms-win-core-synch-l1-2-0',
        'api-ms-win-core-winrt-error-l1-1-0'
    ) | ForEach-Object { "$_.dll" }
    $imports = @{}
    foreach ($index in 1, 13) {
        $rva = Read-Dword ($directory + 8 * $index)
        $length = Read-Dword ($directory + 8 * $index + 4)
        if ($index -eq 13 -and !$rva -and !$length) { continue }
        $stride = if ($index -eq 1) { 20 } else { 32 }
        $nameField = if ($index -eq 1) { 12 } else { 4 }
        $table = Resolve-Rva $rva $length
        for ($position = 0; ; $position += $stride) {
            if ($position + $stride -gt $length -or $position -gt 65536) {
                throw 'Invalid PE import descriptor table.'
            }
            $entry = $table + $position
            $nameRva = Read-Dword ($entry + $nameField)
            if (!$nameRva) {
                for ($j = 0; $j -lt $stride; $j += 4) {
                    if (Read-Dword ($entry + $j)) { throw 'Incomplete import descriptor.' }
                }
                break
            }
            if ($index -eq 13 -and (Read-Dword $entry) -ne 1) { throw 'Invalid delay-load descriptor.' }
            $nameStart = Resolve-Rva $nameRva 1
            $end = $nameStart
            while ($end -lt $bytes.Length -and $bytes[$end] -and $end - $nameStart -lt 128) { $end++ }
            if ($end -ge $bytes.Length -or $bytes[$end]) { throw 'Unterminated DLL name.' }
            $name = [Text.Encoding]::ASCII.GetString($bytes, $nameStart, $end - $nameStart)
            if ($name -notin $allowed) { throw "Unreviewed DLL dependency '$name'." }
            $imports[$name.ToLowerInvariant()] = $true
        }
    }
    if (!$imports.ContainsKey('kernel32.dll') -or !$imports.ContainsKey('user32.dll')) {
        throw 'Required Windows desktop imports missing.'
    }
    Write-Host "Cliploom $version | $arch | PE32+ Windows GUI | $($imports.Count) reviewed DLL names"
    Write-Host "SHA256 $((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash)"
}

if ($VerifyOnly) {
    Test-CliploomExecutable $OutputPath
    return
}
if (!$Target) {
    $hostLine = rustc -vV | Select-String '^host: '
    if ($LASTEXITCODE -ne 0 -or !$hostLine) { throw 'Cannot determine Rust host.' }
    $Target = $hostLine.Line.Substring(6)
    if ($Target -notin 'x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc', 'x86_64-pc-windows-gnu') {
        throw 'Use a Windows Rust toolchain or specify an installed Windows target.'
    }
}
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $project '.stage/windows' }
if (![IO.Path]::IsPathRooted($targetDir)) { $targetDir = Join-Path $project $targetDir }
$targetDir = [IO.Path]::GetFullPath($targetDir)
$tag = [guid]::NewGuid().ToString('N')
$stage = Join-Path $targetDir "package-$tag"
$destination = [IO.Path]::GetDirectoryName($OutputPath)
$candidate = Join-Path $destination ".cliploom-$tag.exe"
$oldFlags = $env:RUSTFLAGS
[void][IO.Directory]::CreateDirectory($stage)
try {
    $resourcePath = Join-Path $stage 'Cliploom.res'
    New-CliploomResources $resourcePath
    $linkInput = $resourcePath
    if ($Target.EndsWith('-gnu')) {
        $tool = Get-Command x86_64-w64-mingw32-windres, windres -CommandType Application -ErrorAction SilentlyContinue |
            Select-Object -First 1
        if (!$tool) { throw 'The selected MinGW toolchain needs windres.' }
        $linkInput = Join-Path $stage 'Cliploom.o'
        & $tool.Source -J res -O coff -i $resourcePath -o $linkInput
        if ($LASTEXITCODE -ne 0) { throw 'Could not compile the Windows version resource.' }
    } else {
        $env:RUSTFLAGS = "$oldFlags -Ctarget-feature=+crt-static".Trim()
    }
    $arguments = @('rustc', '--locked', '--release', '--bin', 'cliploom',
        '--manifest-path', (Join-Path $project 'Cargo.toml'), '--target', $Target, '--target-dir', $targetDir)
    if ($Offline) { $arguments += '--offline' }
    & cargo @arguments -- -C "link-arg=$linkInput"
    if ($LASTEXITCODE -ne 0) { throw 'Windows release build failed.' }
    $built = Join-Path $targetDir "$Target/release/cliploom.exe"
    [void][IO.Directory]::CreateDirectory($destination)
    [IO.File]::Copy($built, $candidate)
    Test-CliploomExecutable $candidate
    if ([IO.File]::Exists($OutputPath)) {
        # PowerShell coerces $null to "" for a String parameter.
        [IO.File]::Replace($candidate, $OutputPath, [System.Management.Automation.Language.NullString]::Value)
    }
    else { [IO.File]::Move($candidate, $OutputPath) }
    Write-Host "Packaged $OutputPath"
}
finally {
    $env:RUSTFLAGS = $oldFlags
    if ([IO.File]::Exists($candidate)) { [IO.File]::Delete($candidate) }
    [IO.Directory]::Delete($stage, $true)
}
