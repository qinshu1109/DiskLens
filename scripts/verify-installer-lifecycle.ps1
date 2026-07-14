param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('Msi', 'Nsis')]
    [string]$InstallerType,
    [switch]$ConfirmSystemChanges
)

$ErrorActionPreference = 'Stop'

if (-not $ConfirmSystemChanges) {
    throw 'This script installs, launches, and uninstalls DiskLens. Re-run only after explicit user authorization with -ConfirmSystemChanges.'
}

$workspace = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$installerDirectory = [IO.Path]::GetFullPath((Join-Path $workspace 'artifacts\installer'))
$installer = if ($InstallerType -eq 'Msi') {
    Join-Path $installerDirectory 'DiskLens_0.1.3_x64_en-US.msi'
} else {
    Join-Path $installerDirectory 'DiskLens_0.1.3_x64-setup.exe'
}
$installer = [IO.Path]::GetFullPath($installer)
$output = Join-Path $installerDirectory ("lifecycle-{0}.json" -f $InstallerType.ToLowerInvariant())
$appData = Join-Path $env:APPDATA 'io.github.qinshu1109.disklens'
$credentialTarget = 'DiskLens/AI/OpenAICompatible'
$uninstallRoots = @(
    'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'
)

if (-not $installer.StartsWith($installerDirectory, [StringComparison]::OrdinalIgnoreCase)) {
    throw "Installer escaped guarded directory: $installer"
}
if (-not (Test-Path -LiteralPath $installer -PathType Leaf)) {
    throw "Installer missing: $installer"
}

function Get-DiskLensInstall {
    Get-ItemProperty -Path $uninstallRoots -ErrorAction SilentlyContinue |
        Where-Object { $_.DisplayName -eq 'DiskLens' } |
        Select-Object -First 1
}

function Get-CredentialTargetExists {
    $listing = & cmdkey.exe "/list:$credentialTarget" 2>$null
    return [bool]($listing -match [regex]::Escape($credentialTarget))
}

function Get-AppDataFingerprint {
    $result = [ordered]@{}
    foreach ($name in @('advisor-settings.json', 'chat-sessions.json', 'undo.jsonl')) {
        $path = Join-Path $appData $name
        if (Test-Path -LiteralPath $path -PathType Leaf) {
            $result[$name] = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
        }
    }
    return $result
}

function Invoke-Install {
    if ($InstallerType -eq 'Msi') {
        $process = Start-Process -FilePath 'msiexec.exe' -ArgumentList "/i `"$installer`" /qn /norestart" -Wait -PassThru
        if ($process.ExitCode -notin @(0, 3010)) { throw "MSI install failed: $($process.ExitCode)" }
        return $process.ExitCode
    }
    $process = Start-Process -FilePath $installer -ArgumentList '/S' -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "NSIS install failed: $($process.ExitCode)" }
    return $process.ExitCode
}

function Resolve-InstalledExecutable($entry) {
    $candidates = @()
    if ($entry.InstallLocation) {
        $candidates += Join-Path ($entry.InstallLocation.Trim('"')) 'DiskLens.exe'
    }
    if ($entry.DisplayIcon) {
        $candidates += ($entry.DisplayIcon.Trim('"') -replace ',\d+$', '')
    }
    $resolved = $candidates | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
    if (-not $resolved) { throw 'Installed DiskLens executable was not found.' }
    return [IO.Path]::GetFullPath($resolved)
}

function Invoke-LaunchSmoke([string]$executable) {
    $process = Start-Process -FilePath $executable -WorkingDirectory (Split-Path -Parent $executable) -PassThru
    Start-Sleep -Seconds 5
    $running = Get-Process -Id $process.Id -ErrorAction SilentlyContinue
    if (-not $running) { throw 'DiskLens exited during launch smoke.' }
    $actualPath = (Get-CimInstance Win32_Process -Filter "ProcessId=$($process.Id)").ExecutablePath
    $record = [ordered]@{
        path = [IO.Path]::GetFullPath($actualPath)
        sha256 = (Get-FileHash -LiteralPath $executable -Algorithm SHA256).Hash
        pid = $process.Id
        window_title = $running.MainWindowTitle
        file_version = (Get-Item -LiteralPath $executable).VersionInfo.FileVersion
    }
    Stop-Process -Id $process.Id
    if ($record.path -ne [IO.Path]::GetFullPath($executable)) { throw 'Launch smoke process identity mismatch.' }
    if ($record.window_title -ne 'DiskLens · 盘鉴') { throw "Unexpected window title: $($record.window_title)" }
    return $record
}

function Invoke-Uninstall($entry) {
    if ($InstallerType -eq 'Msi') {
        $productCode = $entry.PSChildName
        if ($productCode -notmatch '^\{[0-9A-Fa-f-]{36}\}$') { throw 'MSI product code is unavailable.' }
        $process = Start-Process -FilePath 'msiexec.exe' -ArgumentList "/x $productCode /qn /norestart" -Wait -PassThru
        if ($process.ExitCode -notin @(0, 1605, 3010)) { throw "MSI uninstall failed: $($process.ExitCode)" }
        return $process.ExitCode
    }
    $uninstaller = Join-Path ($entry.InstallLocation.Trim('"')) 'uninstall.exe'
    if (-not (Test-Path -LiteralPath $uninstaller -PathType Leaf)) { throw "NSIS uninstaller missing: $uninstaller" }
    $process = Start-Process -FilePath $uninstaller -ArgumentList '/S' -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "NSIS uninstall failed: $($process.ExitCode)" }
    Start-Sleep -Seconds 2
    return $process.ExitCode
}

if (Get-DiskLensInstall) {
    throw 'DiskLens is already installed. Remove it only under explicit lifecycle authorization, then re-run.'
}

$beforeData = Get-AppDataFingerprint
$credentialBefore = Get-CredentialTargetExists
$record = [ordered]@{
    installer_type = $InstallerType
    installer = $installer
    started_at = (Get-Date).ToString('o')
    credential_target = $credentialTarget
    credential_existed_before = $credentialBefore
}

$record.install_exit_code = Invoke-Install
$entry = Get-DiskLensInstall
if (-not $entry -or $entry.DisplayVersion -ne '0.1.3') {
    throw 'DiskLens 0.1.3 registration was not found after installation.'
}
$record.launch_smoke = Invoke-LaunchSmoke (Resolve-InstalledExecutable $entry)
$installedPath = $record.launch_smoke.path
$record.uninstall_exit_code = Invoke-Uninstall $entry

if (Get-DiskLensInstall) { throw 'DiskLens uninstall registration still exists.' }
if (Test-Path -LiteralPath $installedPath -PathType Leaf) { throw 'Installed DiskLens executable still exists.' }
if (($beforeData | ConvertTo-Json -Compress) -ne ((Get-AppDataFingerprint) | ConvertTo-Json -Compress)) {
    throw 'Application data fingerprint changed during installer lifecycle.'
}
if ($credentialBefore -ne (Get-CredentialTargetExists)) {
    throw 'Credential Manager target existence changed during installer lifecycle.'
}

$record.app_data_preserved = $true
$record.credential_target_preserved = $true
$record.completed_at = (Get-Date).ToString('o')
$record.result = 'passed'
$record | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $output -Encoding utf8
$record | ConvertTo-Json -Depth 6
