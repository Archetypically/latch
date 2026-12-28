$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type -Path .github\probe\desk.cs; [D]::Init()
$os = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
$pol = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System'
"OS: $($os.ProductName) $($os.DisplayVersion) $($os.CurrentBuild).$($os.UBR) $env:PROCESSOR_ARCHITECTURE; EnableLUA $($pol.EnableLUA), ConsentPromptBehaviorAdmin $($pol.ConsentPromptBehaviorAdmin)"
$d='C:\e2e'; New-Item -ItemType Directory -Force $d,"$d\old","$d\new" | Out-Null; icacls $d /grant '*S-1-1-0:(OI)(CI)F' | Out-Null
Copy-Item old\target\release\latch.exe $d\old\; Copy-Item new\latch.exe $d\new\; 'x' | Set-Content $d\old\latch.portable; 'x' | Set-Content $d\new\latch.portable
$csc='C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe'
& $csc /nologo /platform:x64 /out:$d\probe.exe .github\probe\probe.cs
'class G { static void Main() { System.Threading.Thread.Sleep(2500); } }' | Set-Content $d\g.cs; & $csc /nologo /out:$d\Overwatch.exe $d\g.cs
'class Q { static void Main() { System.Threading.EventWaitHandle.OpenExisting("Local\\Latch.Quit").Set(); } }' | Set-Content $d\q.cs; & $csc /nologo /out:$d\quit.exe $d\q.cs
$K='22fb2cd6-0e7b-422b-a0c7-2fad1fd0e716'; $S='6c1e7a52-3f0d-4b8e-9a61-5d2c8e4fb173'
$null=New-Item -Force HKLM:\SOFTWARE\Policies\Microsoft\Windows\OOBE; Set-ItemProperty HKLM:\SOFTWARE\Policies\Microsoft\Windows\OOBE DisablePrivacyExperience 1 -Type DWord; Get-Process WWAHost,UserOOBEBroker -ErrorAction SilentlyContinue | Stop-Process -Force
$bytes=[byte[]]::new(18); [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
$pw=ConvertTo-SecureString ('Aa1!'+[Convert]::ToBase64String($bytes)) -AsPlainText -Force
function New-Person($name,$group) { $u=New-LocalUser -Name $name -Password $pw; Add-LocalGroupMember -SID $group -Member $name; @{ Name=$name; Sid=$u.SID.Value; Cred=[pscredential]::new("$env:COMPUTERNAME\$name",$pw) } }
$std=New-Person latchstd S-1-5-32-545; $adm=New-Person latchadm S-1-5-32-544
function Rules { & $d\probe.exe query $S session; & $d\probe.exe query $K kernel-process }
function InGroup($p) { [bool](Get-LocalGroupMember -SID S-1-5-32-559 | Where-Object { $_.SID.Value -eq $p.Sid }) }
function Log($p) { "C:\Users\$($p.Name)\AppData\Local\Latch\latch.log" }
function AsUser($p,$exe,$arg) { $f="$d\out.txt"; Start-Process $exe -ArgumentList $arg -Credential $p.Cred -WorkingDirectory $d -Wait -NoNewWindow -RedirectStandardOutput $f; Get-Content $f }
function Start-Latch($p,$which) { $script:from=[D]::Size((Log $p)); $script:latch=Start-Process "$d\$which\latch.exe" -Credential $p.Cred -WorkingDirectory "$d\$which" -PassThru; $null=$latch.Handle
  $null=[D]::Wait((Log $p),$from,'detection: ',0,15000); Start-Sleep -Milliseconds 700; Show-Log $p }
function Show-Log($p) { $t=[IO.File]::Open((Log $p),'Open','Read','ReadWrite,Delete'); $null=$t.Seek($script:from,'Begin'); $r=[IO.StreamReader]::new($t).ReadToEnd(); $t.Close(); $r -split "`n" | Where-Object { $_ -match 'event|detection|access|ERROR' } | ForEach-Object { "    $_" } }
function Stop-Latch($p) { AsUser $p $d\quit.exe ' '; if (-not $latch.WaitForExit(8000)) { '  FAIL: Latch did not quit'; $latch.Kill() }; $latch.WaitForExit(); logman query Latch-Process-Events -ets >$null 2>&1; "  session left behind after quit: $($LASTEXITCODE -eq 0)"; $global:LASTEXITCODE=0 }
function Rounds($p,$n) { for($i=1;$i -le $n;$i++) { $at=[D]::Size((Log $p)); $g=Start-Process $d\Overwatch.exe -Credential $p.Cred -WorkingDirectory $d -WindowStyle Hidden -PassThru; $null=$g.Handle
  $a=[D]::Wait((Log $p),$at,"events: overwatch.exe started (pid $($g.Id))",$g.StartTime.ToFileTimeUtc(),6000); $g.WaitForExit(); $b=[D]::Wait((Log $p),$at,"events: overwatch.exe ended (pid $($g.Id))",$g.ExitTime.ToFileTimeUtc(),6000); "  round ${i}: start seen after $a ms, exit seen after $b ms"; Start-Sleep -Milliseconds (300+(Get-Random -Max 300)) } }
function Shot($name) { $h=[D]::Find($latch.Id); if ($h -eq [IntPtr]::Zero) { "  no window for $name"; return }; [D]::Raise($h); Start-Sleep -Milliseconds 1200; $f=[D]::Frame($h); $b=[Drawing.Bitmap]::new($f.Rt-$f.L,$f.B-$f.T); $g=[Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($f.L,$f.T,0,0,$b.Size); $m=[IO.MemoryStream]::new(); $b.Save($m,[Drawing.Imaging.ImageFormat]::Png); "SHOT $name $([Convert]::ToBase64String($m.ToArray()))" }
function Press($text) { $h=[D]::Find($latch.Id); [D]::Raise($h); Start-Sleep -Milliseconds 500; $root=[Windows.Automation.AutomationElement]::FromHandle($h)
  $all=@($root.FindAll('Descendants',[Windows.Automation.Condition]::TrueCondition)); if ($all.Count -lt 3) { Start-Sleep 2; $all=@($root.FindAll('Descendants',[Windows.Automation.Condition]::TrueCondition)) }; $hit=$all | Where-Object { $_.Current.Name -like "$text*" } | Select-Object -Last 1
  if (-not $hit) { "  no element named $text among $($all.Count): " + (($all | ForEach-Object { $_.Current.Name }) -join ' | '); return $false }
  $inv=$null; if ([int]$os.CurrentBuild -ge 26200 -and $hit.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern,[ref]$inv)) { $inv.Invoke(); return "  invoked '$($hit.Current.Name)'" }
  $r=$hit.Current.BoundingRectangle; [D]::Click([int]($r.X+$r.Width/2),[int]($r.Y+$r.Height/2)); "  pressed '$($hit.Current.Name)'" }
function Wait-Log($p,$text,$at) { $ms=[D]::Wait((Log $p),$at,$text,0,15000); "  log '$text': $(if ($ms -ge 0) {'yes'} else {'FAIL, not seen'})" }

'=== rules at the start'; $r0=Rules; $r0
foreach ($p in $std,$adm) { Add-LocalGroupMember -SID S-1-5-32-559 -Member $p.Name }
$h=Start-Process $d\new\latch.exe -ArgumentList '--grant-event-access',$std.Sid -Wait -PassThru; $rStd=Rules
'=== 5. administrator without elevation, in the group: press the buttons'; AsUser $adm $d\probe.exe whoami; Start-Latch $adm new; Start-Sleep 4; Shot ask
$at=[D]::Size((Log $adm)); Press 'Allow'; Start-Sleep 4; if ((Show-Log $adm) -notmatch 'asking Windows') { Shot unpressed; Press 'Allow' }; Wait-Log $adm 'detection: event-driven' $at; Start-Sleep 1; Show-Log $adm; Shot allowed; Rounds $adm 4
$at=[D]::Size((Log $adm)); Press 'Remove'; Wait-Log $adm 'detection: polling, as the config asks' $at; Start-Sleep 1; Show-Log $adm; Shot removed; Stop-Latch $adm
"  still in the group: $(InGroup $adm)"; $r5=Rules; "  the other user's rules untouched, this one's gone: $(($r5 -join '') -eq ($rStd -join ''))"
Remove-LocalGroupMember -SID S-1-5-32-559 -Member $adm.Name
'=== 5b. the same account, out of the group'; AsUser $adm $d\probe.exe whoami; Start-Latch $adm new; Start-Sleep 1
if ([D]::Find($latch.Id) -eq [IntPtr]::Zero) { Start-Process "$d\new\latch.exe" -Credential $adm.Cred -WorkingDirectory "$d\new"; Start-Sleep 3 }
Press 'General'; Start-Sleep 1; Press 'Event-driven'; Start-Sleep 2
$at=[D]::Size((Log $adm)); Press 'Allow'; Start-Sleep 4; if ((Show-Log $adm) -notmatch 'asking Windows') { Shot unpressed; Press 'Allow' }; Wait-Log $adm 'detection: event-driven' $at; Start-Sleep 1; Rounds $adm 2
$at=[D]::Size((Log $adm)); Press 'Remove'; Wait-Log $adm 'detection: polling, as the config asks' $at; Start-Sleep 1; Show-Log $adm; logman query Latch-Process-Events -ets >$null 2>&1; "  session still there after Remove: $($LASTEXITCODE -eq 0)"; Stop-Latch $adm
'=== 6. remove for the standard user'
$h=Start-Process $d\new\latch.exe -ArgumentList '--remove-event-access',$std.Sid -Wait -PassThru; "  helper exit $($h.ExitCode)"; $r6=Rules; "  rules back to the start: $(($r6 -join '') -eq ($r0 -join ''))"; if (($r6 -join '') -ne ($r0 -join '')) { $r6 }
"  still in the group: $(InGroup $std)"; Start-Latch $std new; Stop-Latch $std
Remove-LocalGroupMember -SID S-1-5-32-559 -Member $std.Name
exit 0
