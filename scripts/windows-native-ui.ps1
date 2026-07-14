param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('select-folder', 'drag-directory')]
    [string]$Action,

    [Parameter(Mandatory = $true)]
    [int]$AppProcessId,

    [Parameter(Mandatory = $true)]
    [string]$DirectoryPath,

    [string]$DirectoryName,
    [int]$TargetX,
    [int]$TargetY
)

$ErrorActionPreference = 'Stop'

Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;

public static class PinkbinNativeUi {
    public delegate bool EnumWindowsCallback(IntPtr handle, IntPtr state);

    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left; public int Top; public int Right; public int Bottom; }

    [DllImport("user32.dll")]
    public static extern bool EnumWindows(EnumWindowsCallback callback, IntPtr state);

    [DllImport("user32.dll")]
    public static extern bool EnumChildWindows(IntPtr parent, EnumWindowsCallback callback, IntPtr state);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetClassName(IntPtr handle, StringBuilder value, int length);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetWindowText(IntPtr handle, StringBuilder value, int length);

    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr handle, out uint processId);

    [DllImport("user32.dll")]
    public static extern IntPtr GetDlgItem(IntPtr dialog, int id);

    [DllImport("user32.dll")]
    public static extern int GetDlgCtrlID(IntPtr handle);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr SendMessage(IntPtr handle, uint message, IntPtr wParam, string lParam);

    [DllImport("user32.dll")]
    public static extern IntPtr SendMessage(IntPtr handle, uint message, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll")]
    public static extern bool SetWindowPos(IntPtr handle, IntPtr insertAfter, int x, int y, int width, int height, uint flags);

    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr handle);

    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr handle, out Rect rect);

    [DllImport("user32.dll")]
    public static extern bool SetCursorPos(int x, int y);

    [DllImport("user32.dll")]
    public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extraInfo);

    [DllImport("user32.dll")]
    public static extern bool PostMessage(IntPtr handle, uint message, IntPtr wParam, IntPtr lParam);
}
'@

function Find-Dialog([int]$processId) {
    $script:foundDialog = [IntPtr]::Zero
    [PinkbinNativeUi]::EnumWindows({
        param($handle, $state)
        $owner = 0
        [void][PinkbinNativeUi]::GetWindowThreadProcessId($handle, [ref]$owner)
        if ($owner -eq $processId) {
            $className = New-Object System.Text.StringBuilder 64
            [void][PinkbinNativeUi]::GetClassName($handle, $className, 64)
            if ($className.ToString() -eq '#32770') {
                $script:foundDialog = $handle
                return $false
            }
        }
        return $true
    }, [IntPtr]::Zero) | Out-Null
    return $script:foundDialog
}

if ($Action -eq 'select-folder') {
    $deadline = (Get-Date).AddSeconds(10)
    do {
        $dialog = Find-Dialog $AppProcessId
        if ($dialog -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 100
    } while ((Get-Date) -lt $deadline)
    if ($dialog -eq [IntPtr]::Zero) { throw 'DiskLens folder dialog did not appear' }

    $controlsDeadline = (Get-Date).AddSeconds(5)
    do {
        $folderField = [PinkbinNativeUi]::GetDlgItem($dialog, 1152)
        $acceptButton = [PinkbinNativeUi]::GetDlgItem($dialog, 1)
        if ($folderField -ne [IntPtr]::Zero -and $acceptButton -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 100
    } while ((Get-Date) -lt $controlsDeadline)
    if ($folderField -eq [IntPtr]::Zero -or $acceptButton -eq [IntPtr]::Zero) {
        throw 'DiskLens folder dialog controls are unavailable'
    }
    $addressDeadline = (Get-Date).AddSeconds(10)
    do {
        $script:addressEdit = [IntPtr]::Zero
        [PinkbinNativeUi]::EnumChildWindows($dialog, {
            param($handle, $state)
            $className = New-Object System.Text.StringBuilder 64
            [void][PinkbinNativeUi]::GetClassName($handle, $className, 64)
            if ($className.ToString() -eq 'Edit' -and [PinkbinNativeUi]::GetDlgCtrlID($handle) -eq 41477) {
                $script:addressEdit = $handle
                return $false
            }
            return $true
        }, [IntPtr]::Zero) | Out-Null
        if ($script:addressEdit -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 100
    } while ((Get-Date) -lt $addressDeadline)
    if ($script:addressEdit -eq [IntPtr]::Zero) { throw 'Folder dialog address editor is unavailable' }

    $addressRect = New-Object PinkbinNativeUi+Rect
    $buttonRect = New-Object PinkbinNativeUi+Rect
    if (-not [PinkbinNativeUi]::GetWindowRect($script:addressEdit, [ref]$addressRect) -or
        -not [PinkbinNativeUi]::GetWindowRect($acceptButton, [ref]$buttonRect)) {
        throw 'Cannot read the folder dialog control bounds'
    }
    Add-Type -AssemblyName System.Windows.Forms
    [void][PinkbinNativeUi]::SetForegroundWindow($dialog)
    Start-Sleep -Milliseconds 500
    [void][PinkbinNativeUi]::SetCursorPos(
        [int](($addressRect.Left + $addressRect.Right) / 2),
        [int](($addressRect.Top + $addressRect.Bottom) / 2)
    )
    [PinkbinNativeUi]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    [PinkbinNativeUi]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 150
    $previousClipboard = [System.Windows.Forms.Clipboard]::GetDataObject()
    try {
        [System.Windows.Forms.Clipboard]::SetText($DirectoryPath)
        [System.Windows.Forms.SendKeys]::SendWait('^a')
        [System.Windows.Forms.SendKeys]::SendWait('^v')
        Start-Sleep -Milliseconds 300
        $enteredPath = New-Object System.Text.StringBuilder 2048
        [void][PinkbinNativeUi]::GetWindowText($script:addressEdit, $enteredPath, 2048)
        if (-not $enteredPath.ToString().Equals($DirectoryPath, [StringComparison]::OrdinalIgnoreCase)) {
            throw "Folder path input mismatch: $($enteredPath.ToString())"
        }
    } finally {
        if ($null -eq $previousClipboard) {
            [System.Windows.Forms.Clipboard]::Clear()
        } else {
            [System.Windows.Forms.Clipboard]::SetDataObject($previousClipboard, $true)
        }
    }
    [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
    Start-Sleep -Milliseconds 1000
    [void][PinkbinNativeUi]::SetCursorPos(
        [int](($buttonRect.Left + $buttonRect.Right) / 2),
        [int](($buttonRect.Top + $buttonRect.Bottom) / 2)
    )
    [PinkbinNativeUi]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [PinkbinNativeUi]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
    [pscustomobject]@{ action = $Action; path = $DirectoryPath } | ConvertTo-Json -Compress
    exit 0
}

if ([string]::IsNullOrWhiteSpace($DirectoryName)) { throw 'DirectoryName is required for drag-directory' }
Add-Type -AssemblyName UIAutomationClient
$appHandle = (Get-Process -Id $AppProcessId).MainWindowHandle
if ($appHandle -eq [IntPtr]::Zero) { throw 'DiskLens main window is unavailable' }

Start-Process explorer.exe -ArgumentList $DirectoryPath
$shell = New-Object -ComObject Shell.Application
$deadline = (Get-Date).AddSeconds(10)
do {
    $explorerWindow = $shell.Windows() | Where-Object {
        try {
            $location = [Uri]::UnescapeDataString($_.LocationURL).Replace('file:///', '').Replace('/', '\')
            $location.TrimEnd('\').Equals($DirectoryPath.TrimEnd('\'), [StringComparison]::OrdinalIgnoreCase)
        } catch { $false }
    } | Select-Object -First 1
    if ($explorerWindow) { break }
    Start-Sleep -Milliseconds 150
} while ((Get-Date) -lt $deadline)
if (-not $explorerWindow) { throw 'Explorer fixture window did not appear' }

$explorerHandle = [IntPtr][long]$explorerWindow.HWND
[void][PinkbinNativeUi]::SetWindowPos($appHandle, [IntPtr]::Zero, 0, 0, 1200, 800, 4)
[void][PinkbinNativeUi]::SetWindowPos($explorerHandle, [IntPtr]::Zero, 1200, 0, 720, 800, 4)
[void][PinkbinNativeUi]::SetForegroundWindow($explorerHandle)
Start-Sleep -Milliseconds 500

$explorerElement = [System.Windows.Automation.AutomationElement]::FromHandle($explorerHandle)
$nameCondition = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::NameProperty,
    $DirectoryName
)
$item = $explorerElement.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $nameCondition)
if (-not $item -or $item.Current.IsOffscreen) { throw "Explorer item is unavailable: $DirectoryName" }
$source = $item.Current.BoundingRectangle
$appRect = New-Object PinkbinNativeUi+Rect
if (-not [PinkbinNativeUi]::GetWindowRect($appHandle, [ref]$appRect)) { throw 'Cannot read DiskLens window bounds' }
$sourceX = [int]($source.X + $source.Width / 2)
$sourceY = [int]($source.Y + $source.Height / 2)
$destinationX = $appRect.Left + $TargetX
$destinationY = $appRect.Top + $TargetY

[void][PinkbinNativeUi]::SetCursorPos($sourceX, $sourceY)
[PinkbinNativeUi]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 150
for ($step = 1; $step -le 30; $step++) {
    $x = [int]($sourceX + (($destinationX - $sourceX) * $step / 30))
    $y = [int]($sourceY + (($destinationY - $sourceY) * $step / 30))
    [void][PinkbinNativeUi]::SetCursorPos($x, $y)
    Start-Sleep -Milliseconds 25
}
Start-Sleep -Milliseconds 250
[PinkbinNativeUi]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 1000
[void][PinkbinNativeUi]::PostMessage($explorerHandle, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
[pscustomobject]@{
    action = $Action
    path = (Join-Path $DirectoryPath $DirectoryName)
    source = @($sourceX, $sourceY)
    destination = @($destinationX, $destinationY)
} | ConvertTo-Json -Compress
