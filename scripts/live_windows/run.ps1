# Live check of detty on Windows itself, in real terminals and over Windows' ssh server.
#
#     scripts/live_windows/run.ps1 -Program detty.exe -Folder OUT
#
# Only for machines in CI: it starts an ssh server and lets a new key log in. A terminal
# without a report is "not tested". check_reports.py makes that a failure.
param(
    [Parameter(Mandatory)] [string] $Program,
    [Parameter(Mandatory)] [string] $Folder,
    [int] $Seconds = 30
)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'only for machines in CI' }
New-Item -ItemType Directory -Force $Folder | Out-Null
$Folder = (Resolve-Path $Folder).Path
$Program = (Resolve-Path $Program).Path
$inside = Join-Path $PSScriptRoot 'inside.cmd'
$ssh = "$env:SystemRoot\System32\OpenSSH\ssh.exe"
$mintty = 'C:\Program Files\Git\usr\bin\mintty.exe'

function Set-Version([string[]] $names, [string] $version) {
    foreach ($name in $names) { Set-Content "$Folder/$name.version" $version }
}
$console = "Windows $((Get-CimInstance Win32_OperatingSystem).Version)"
Set-Version 'console', 'ssh-from-console' $console
# This module can't be loaded everywhere.
$terminal = try { Get-AppxPackage Microsoft.WindowsTerminal } catch { $null }
if ($terminal) { Set-Version 'windows-terminal' $terminal.Version }
if (Test-Path $mintty) {
    $version = (& $mintty --version | Select-Object -First 1) -replace "^mintty '?([0-9.]+).*", '$1'
    Set-Version 'git-bash', 'git-bash-pipes', 'ssh-from-git-bash' $version
}

function Start-Ssh {
    if (-not (Get-Service sshd -ErrorAction SilentlyContinue)) {
        Add-WindowsCapability -Online -Name 'OpenSSH.Server~~~~0.0.1.0' | Out-Null
    }
    Start-Service sshd
    $key = Join-Path $env:RUNNER_TEMP 'key'
    ssh-keygen -q -t ed25519 -N '' -f $key
    $allowed = "$env:ProgramData\ssh\administrators_authorized_keys"
    Copy-Item "$key.pub" $allowed
    icacls $allowed /inheritance:r /grant 'Administrators:F' /grant 'SYSTEM:F' | Out-Null
    "-i $key -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=NUL -o LogLevel=ERROR -tt localhost"
}

# Git Bash as its own shortcut starts it, but with a script.
function Start-GitBash([string] $name, [string] $command, [string] $msys = '') {
    $env:MSYS = $msys
    try { Start-Process $mintty "-t $name -e /usr/bin/bash --login -c `"$command`"" } finally { $env:MSYS = $null }
}
function For-Bash([string] $path) { $path.Replace('\', '/') }
$script = "$(For-Bash "$PSScriptRoot/inside.sh")"
$arguments = "$(For-Bash $Folder) $(For-Bash $Program)"

function Save-Screen([string] $name) {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $size = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object System.Drawing.Bitmap $size.Width, $size.Height
    [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size)
    $picture.Save((Join-Path $Folder "$name.png"))
}

function Try-It([string] $name, [scriptblock] $start) {
    Write-Host "`n================ $name"
    try { & $start } catch { Write-Host "::warning::$name can't start: $_"; return }
    $until = (Get-Date).AddSeconds($Seconds)
    while (-not (Test-Path "$Folder/$name.done") -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 300 }
    foreach ($part in 'around.txt', 'errors.txt', 'txt') {
        if (Test-Path "$Folder/$name.$part") { Get-Content "$Folder/$name.$part" | Write-Host }
    }
    if (-not (Test-Path "$Folder/$name.done")) {
        Write-Host "::warning::$name gave no report"
        try { Save-Screen $name } catch { Write-Host "no picture of the screen: $_" }
        Get-Process | Where-Object { $_.MainWindowTitle -or $_.Name -match 'terminal|ssh|mintty' } |
            Format-Table Id, Name, MainWindowTitle | Out-String | Write-Host
    }
}

Try-It 'console' { Start-Process conhost.exe "cmd.exe /c $inside console $Folder $Program" }
if ($terminal) {
    # Without the short command, which isn't there for every account, from its own folder.
    $wt = if (Get-Command wt.exe -ErrorAction SilentlyContinue) { 'wt.exe' } else { "$($terminal.InstallLocation)\wt.exe" }
    Try-It 'windows-terminal' { Start-Process $wt "-w new cmd.exe /c $inside windows-terminal $Folder $Program" }
}
Try-It 'git-bash' { Start-GitBash 'git-bash' "sh $script git-bash $arguments" }
Try-It 'git-bash-pipes' { Start-GitBash 'git-bash-pipes' "sh $script git-bash-pipes $arguments" 'disable_pcon' }

$options = try { Start-Ssh } catch { Write-Host "::warning::no ssh server: $_" }
if ($options) {
    Try-It 'ssh-from-console' {
        Start-Process conhost.exe "$ssh $options $inside ssh-from-console $Folder $Program"
    }
    # In a script, because backslashes don't survive the command line of mintty.
    Try-It 'ssh-from-git-bash' {
        $file = Join-Path $env:RUNNER_TEMP 'ssh.sh'
        $words = "$ssh $options $inside ssh-from-git-bash $Folder $Program".Split(' ')
        # Without a line end of Windows, which would become part of the last word.
        [IO.File]::WriteAllText($file, (($words | ForEach-Object { "'$_'" }) -join ' '))
        Start-GitBash 'ssh-from-git-bash' "sh $(For-Bash $file)"
    }
}
exit 0
