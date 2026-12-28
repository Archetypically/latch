# TEMPORARY (wip/prerelease-* only), Windows PowerShell: an administrator
# without elevation who already sits in Performance Log Users, Evan's state in
# beta.1, starts the old build and then the new one.
param([Parameter(Mandatory)] [string] $Old, [Parameter(Mandatory)] [string] $New)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -Path "$PSScriptRoot\desk.cs"; [D]::Init()
$bytes = [byte[]]::new(18); [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
$pw = ConvertTo-SecureString ('Aa1!' + [Convert]::ToBase64String($bytes)) -AsPlainText -Force
$null = New-LocalUser -Name latchadm -Password $pw
Add-LocalGroupMember -SID S-1-5-32-544 -Member latchadm
Add-LocalGroupMember -SID S-1-5-32-559 -Member latchadm
$cred = [pscredential]::new("$env:COMPUTERNAME\latchadm", $pw)
$d = 'C:\up'; New-Item -ItemType Directory -Force "$d\old", "$d\new" | Out-Null
icacls $d /grant '*S-1-1-0:(OI)(CI)F' | Out-Null
Copy-Item $Old "$d\old\latch.exe"; Copy-Item $New "$d\new\latch.exe"
'x' | Set-Content "$d\old\latch.portable"; 'x' | Set-Content "$d\new\latch.portable"
$log = 'C:\Users\latchadm\AppData\Local\Latch\latch.log'
$ok = $false
foreach ($which in 'old', 'new') {
    $from = [D]::Size($log)
    $p = Start-Process "$d\$which\latch.exe" -Credential $cred -LoadUserProfile -WorkingDirectory "$d\$which" -PassThru; $null = $p.Handle
    $h = [IntPtr]::Zero
    for ($i = 0; $i -lt 100 -and $h -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 100; $h = [D]::Find($p.Id) }
    Start-Sleep 1
    Write-Host "--- $which build; settings opens by itself: $($h -ne [IntPtr]::Zero)"
    if (Test-Path $log) {
        $t = [IO.File]::Open($log, 'Open', 'Read', 'ReadWrite,Delete'); $null = $t.Seek($from, 'Begin')
        $text = [IO.StreamReader]::new($t).ReadToEnd(); $t.Close()
        $text -split "`n" | Where-Object { $_ -match 'starting|event|detection|access|ERROR' } | ForEach-Object { Write-Host "    $_" }
        if ($which -eq 'new') { $ok = $h -ne [IntPtr]::Zero -and $text -match 'asking once, in settings' }
    } else { Write-Host '    no log'; Get-ChildItem C:\Users -Name | ForEach-Object { Write-Host "    C:\Users\$_" } }
    if ($h -ne [IntPtr]::Zero) {
        [D]::Raise($h); Start-Sleep -Milliseconds 1500; $f = [D]::Frame($h)
        $b = [Drawing.Bitmap]::new($f.Rt - $f.L, $f.B - $f.T); $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($f.L, $f.T, 0, 0, $b.Size)
        $m = [IO.MemoryStream]::new(); $b.Save($m, [Drawing.Imaging.ImageFormat]::Png); Write-Host "SHOT access-$which $([Convert]::ToBase64String($m.ToArray()))"
    }
    if (-not $p.HasExited) { $p.Kill(); $p.WaitForExit() }
    Start-Sleep 2
}
if (-not $ok) { throw 'the new build did not open settings with the ask' }
Write-Host 'pass  the new build opens settings by itself with the ask'
