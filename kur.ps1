$ErrorActionPreference = 'Stop'
$src = $PSScriptRoot
$dir = Join-Path $env:LOCALAPPDATA 'Ada'
$exe = Join-Path $dir 'ada.exe'

Push-Location $src
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw 'Derleme başarısız' }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force $dir | Out-Null
Get-ChildItem $dir -Filter 'ada.old*.exe' -ErrorAction SilentlyContinue | ForEach-Object { try { Remove-Item $_.FullName -Force -ErrorAction Stop } catch {} }
if (Test-Path $exe) {
    try { Remove-Item $exe -Force -ErrorAction Stop }
    catch { Rename-Item $exe ("ada.old-{0}.exe" -f [DateTime]::Now.Ticks) -Force }
}
Copy-Item (Join-Path $src 'target\release\ada.exe') $exe

$lnk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Ada.lnk'
$sh = New-Object -ComObject WScript.Shell
$s = $sh.CreateShortcut($lnk)
$s.TargetPath = $exe
$s.WorkingDirectory = $dir
$s.IconLocation = "$exe,0"
$s.Description = 'Ada'
$s.Save()

$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$hasRun = [bool](Get-ItemProperty $run -ErrorAction SilentlyContinue).Ada
$hasTask = [bool](Get-ScheduledTask -TaskName 'Ada' -ErrorAction SilentlyContinue)
if ($hasRun -or $hasTask) {
    $u = "$env:USERDOMAIN\$env:USERNAME"
    try {
        $a = New-ScheduledTaskAction -Execute $exe -Argument '--autostart'
        $t = New-ScheduledTaskTrigger -AtLogOn -User $u
        $st = New-ScheduledTaskSettingsSet -Priority 4 -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances IgnoreNew
        $p = New-ScheduledTaskPrincipal -UserId $u -LogonType Interactive -RunLevel Limited
        Register-ScheduledTask -TaskName 'Ada' -Action $a -Trigger $t -Settings $st -Principal $p -Force | Out-Null
        if ($hasRun) { Remove-ItemProperty $run -Name Ada }
        Write-Host 'Windows ile başlat: oturum açılınca hemen (Görev Zamanlayıcı)'
    } catch {
        Set-ItemProperty $run -Name Ada -Value "`"$exe`" --autostart"
        Write-Host 'Windows ile başlat: Başlangıç kaydı (görev oluşturulamadı)'
    }
}

$running = Get-Process ada -ErrorAction SilentlyContinue
if ($running) {
    Write-Host "Kuruldu: $exe  (Ada açık; kapatıp kısayoldan açınca yeni sürüm gelir)"
} else {
    Write-Host "Kuruldu: $exe"
}
