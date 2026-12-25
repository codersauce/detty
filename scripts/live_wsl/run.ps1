# Live check of detty in WSL, in real terminals on Windows.
#
#     scripts/live_wsl/run.ps1 -Folder OUT -Cases alone
#     scripts/live_wsl/run.ps1 -Folder OUT -Cases windows-terminal, windows-terminal-tmux, console
#
# Needs detty as /usr/local/bin/detty in the default distribution. A terminal that didn't
# start is "not tested", which fails too: it must not look like a success.
param(
    [Parameter(Mandatory)] [string] $Folder,
    [Parameter(Mandatory)] [string[]] $Cases,
    [int] $Seconds = 60
)
$ErrorActionPreference = 'Stop'
$env:WSL_UTF8 = '1'

New-Item -ItemType Directory -Force $Folder | Out-Null
$Folder = (Resolve-Path $Folder).Path
function In-Wsl([string] $path) { (wsl.exe wslpath -a $path.Replace('\', '/')).Trim() }
$inside = In-Wsl (Join-Path $PSScriptRoot 'inside.sh')
$out = In-Wsl $Folder

function Save-Screen([string] $name) {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $size = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object System.Drawing.Bitmap $size.Width, $size.Height
    [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size)
    $picture.Save((Join-Path $Folder "$name.png"))
}

$windows = (Get-CimInstance Win32_OperatingSystem).Version
Set-Content "$Folder/console.version" "Windows $windows"
$terminal = Get-AppxPackage Microsoft.WindowsTerminal
if ($terminal) { Set-Content "$Folder/windows-terminal.version" $terminal.Version }

$failed = $false
foreach ($case in $Cases) {
    $run = "wsl.exe sh $inside $case $out"
    switch ($case) {
        'alone'                 { wsl.exe sh $inside $case $out }
        'windows-terminal'      { Start-Process wt.exe "-w new $run" }
        'windows-terminal-tmux' { Start-Process wt.exe "-w new $run tmux" }
        'console'               { Start-Process conhost.exe $run }
        default                 { throw "unknown case $case" }
    }
    $until = (Get-Date).AddSeconds($Seconds)
    while (-not (Test-Path "$Folder/$case.done") -and (Get-Date) -lt $until) { Start-Sleep 1 }

    Write-Host "`n================ $case"
    if (Test-Path "$Folder/$case.done") {
        Get-ChildItem $Folder -Filter "$case.*" | Where-Object Extension -eq '.txt' |
            ForEach-Object { Write-Host "---- $($_.Name)"; Get-Content $_ | Write-Host }
    } else {
        Write-Host "::error::$case is not tested: no report after $Seconds seconds"
        try { Save-Screen $case } catch { Write-Host "no picture of the screen: $_" }
        Get-Process | Where-Object MainWindowTitle | Format-Table Id, Name, MainWindowTitle | Out-Host
        $failed = $true
    }
}
if ($failed) { exit 1 }
