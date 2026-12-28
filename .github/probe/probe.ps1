$ErrorActionPreference='Stop'
$os = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
"OS: $($os.ProductName) $($os.DisplayVersion) $($os.CurrentBuild).$($os.UBR) $env:PROCESSOR_ARCHITECTURE"
"EnableLUA: $((Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System').EnableLUA)"
$d = 'C:\probe'; New-Item -ItemType Directory -Force $d | Out-Null
icacls $d /grant '*S-1-1-0:(OI)(CI)F' | Out-Null
& C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe /nologo /platform:x64 /out:$d\probe.exe .github\probe\probe.cs
if ($LASTEXITCODE) { throw 'csc' }
$K='22fb2cd6-0e7b-422b-a0c7-2fad1fd0e716'; $S='6c1e7a52-3f0d-4b8e-9a61-5d2c8e4fb173'; $D0='0811c1af-7a07-4a06-82ed-869455cdf713'
$others = '1c95126e-7eea-49a9-a3fe-a378b03ddb4d','edd08927-9cc4-4e65-b970-c2560fb5c289'  # DNS-Client, Kernel-File
$bytes = [byte[]]::new(18); [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
$pw = ConvertTo-SecureString ('Aa1!' + [Convert]::ToBase64String($bytes)) -AsPlainText -Force
$u = New-LocalUser -Name latchprobe -Password $pw -AccountNeverExpires
Add-LocalGroupMember -SID S-1-5-32-545 -Member latchprobe
$sid = $u.SID.Value
$cred = [pscredential]::new("$env:COMPUTERNAME\latchprobe", $pw)
function AsUser { $f="$d\out.txt"; Start-Process -FilePath $d\probe.exe -ArgumentList $args -Credential $cred -WorkingDirectory $d -Wait -NoNewWindow -RedirectStandardOutput $f -RedirectStandardError "$d\err.txt" -LoadUserProfile; Get-Content $f,"$d\err.txt" }
function State($t) { "--- $t"; AsUser whoami; AsUser trace $K @others }
'=== defaults'
& $d\probe.exe list
& $d\probe.exe query $D0 default; & $d\probe.exe query $K kernel-process; & $d\probe.exe query $S session; & $d\probe.exe query $others[1] kernel-file
State 'A: standard user, nothing granted'
Add-LocalGroupMember -SID S-1-5-32-559 -Member latchprobe
State 'B: in Performance Log Users only'
& $d\probe.exe grant $K $sid 80
& $d\probe.exe query $K kernel-process
State 'C: group + enable right on Kernel-Process'
& $d\probe.exe remove $K; & $d\probe.exe query $K 'kernel-process after EventAccessRemove'
State 'C2: group, provider entry removed'
Remove-LocalGroupMember -SID S-1-5-32-559 -Member latchprobe
& $d\probe.exe grant $S $sid 421; & $d\probe.exe grant $K $sid 80
& $d\probe.exe query $S session; & $d\probe.exe query $K kernel-process
State 'D: narrow grant only'
& $d\probe.exe remove $S; & $d\probe.exe query $S session
Remove-LocalUser latchprobe
