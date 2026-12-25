# Tries windows-answers.exe in every kind of terminal that this machine has.
#
#     scripts/windows_answers/run.ps1 -Program windows-answers.exe -Folder OUT
#
# Only for machines in CI: it starts an ssh server and lets a new key log in.
param(
    [Parameter(Mandatory)] [string] $Program,
    [Parameter(Mandatory)] [string] $Folder,
    [int] $Seconds = 40
)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'only for machines in CI' }
New-Item -ItemType Directory -Force $Folder | Out-Null
$Folder = (Resolve-Path $Folder).Path
$Program = (Resolve-Path $Program).Path

# The parts whose version decides who answers.
$versions = @("Windows $((Get-CimInstance Win32_OperatingSystem).Version)")
$versions += "conhost $((Get-Item $env:SystemRoot\System32\conhost.exe).VersionInfo.ProductVersion)"
# This module can't be loaded everywhere.
$terminal = try { Get-AppxPackage Microsoft.WindowsTerminal } catch { $null }
$versions += "Windows Terminal $(if ($terminal) { $terminal.Version } else { 'is missing' })"
$mintty = 'C:\Program Files\Git\usr\bin\mintty.exe'
if (Test-Path $mintty) { $versions += "mintty $((& $mintty --version | Select-Object -First 1))" }
$versions | Tee-Object "$Folder/versions.txt"

function Try-It([string] $name, [scriptblock] $start) {
    Write-Host "`n================ $name"
    try { & $start } catch { Write-Host "::warning::$name is not tested: $_"; return }
    $until = (Get-Date).AddSeconds($Seconds)
    # The last line of a report is "end".
    while ((Get-Date) -lt $until) {
        if ((Test-Path "$Folder/$name.txt") -and (Get-Content "$Folder/$name.txt" -Tail 1) -eq 'end') { break }
        Start-Sleep -Milliseconds 500
    }
    if (Test-Path "$Folder/$name.txt") { Get-Content "$Folder/$name.txt" | Write-Host }
    else {
        Write-Host "::warning::$name is not tested: no report"
        Get-Process | Where-Object MainWindowTitle | Format-Table Name, MainWindowTitle | Out-String | Write-Host
    }
    if (Test-Path "$Folder/$name.log") {
        Write-Host "---- what the terminal got"
        Get-Content "$Folder/$name.log" | Write-Host
    }
}

foreach ($kind in 'silent', 'marked') {
    Try-It "conpty-$kind" { & $Program show $kind "$Folder/conpty-$kind.log" $Program ask "$Folder/conpty-$kind.txt" }
}
Try-It 'console-window' { Start-Process conhost.exe "$Program ask $Folder/console-window.txt" }
Try-It 'windows-terminal' {
    if (-not $terminal) { throw 'it is not installed' }
    Start-Process wt.exe "-w new $Program ask $Folder/windows-terminal.txt"
}
# Many people have an older one. It brings its own ConPTY.
foreach ($version in '1.21.10351.0', '1.22.12111.0') {
    Try-It "windows-terminal-$version" {
        $zip = Join-Path $env:RUNNER_TEMP "$version.zip"
        $url = "https://github.com/microsoft/terminal/releases/download/v$version/Microsoft.WindowsTerminal_${version}_x64.zip"
        Invoke-WebRequest $url -OutFile $zip
        Expand-Archive $zip (Join-Path $env:RUNNER_TEMP $version)
        $exe = Get-ChildItem (Join-Path $env:RUNNER_TEMP $version) -Recurse -Filter WindowsTerminal.exe
        Start-Process $exe.FullName "-w new $Program ask $Folder/windows-terminal-$version.txt"
    }
}
foreach ($pcon in 'enable_pcon', 'disable_pcon') {
    Try-It "mintty-$pcon" {
        if (-not (Test-Path $mintty)) { throw 'it is not installed' }
        $env:MSYS = $pcon
        try { Start-Process $mintty "-e $Program ask $Folder/mintty-$pcon.txt" } finally { $env:MSYS = $null }
    }
}

Write-Host "`n================ the ssh server"
$ready = $false
try {
    if (-not (Get-Service sshd -ErrorAction SilentlyContinue)) {
        Add-WindowsCapability -Online -Name 'OpenSSH.Server~~~~0.0.1.0' | Out-Null
    }
    Start-Service sshd
    $key = Join-Path $env:RUNNER_TEMP 'key'
    ssh-keygen -q -t ed25519 -N '' -f $key
    $allowed = "$env:ProgramData\ssh\administrators_authorized_keys"
    Copy-Item "$key.pub" $allowed
    icacls $allowed /inheritance:r /grant 'Administrators:F' /grant 'SYSTEM:F' | Out-Null
    $options = "-i $key -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=NUL -o LogLevel=ERROR"
    $ssh = "$env:SystemRoot\System32\OpenSSH\ssh.exe"
    & $ssh $options.Split(' ') localhost 'ver'
    $ready = $LASTEXITCODE -eq 0
} catch { Write-Host "::warning::no ssh server: $_" }
if ($ready) {
    foreach ($kind in 'silent', 'marked') {
        Try-It "ssh-$kind" {
            & $Program show $kind "$Folder/ssh-$kind.log" $ssh $options.Split(' ') -tt localhost $Program ask "$Folder/ssh-$kind.txt"
        }
    }
} else { Write-Host '::warning::ssh is not tested' }
exit 0
