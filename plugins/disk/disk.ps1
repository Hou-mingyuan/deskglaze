# 第一行显示在顶栏，--- 之后是菜单
param([int]$warn = 20)
$d = [IO.DriveInfo]::GetDrives() | Where-Object { $_.DriveType -eq 'Fixed' -and $_.IsReady }
$c = $d | Where-Object { $_.Name -eq "$env:SystemDrive\" }
$free = [math]::Round($c.AvailableFreeSpace / 1GB)
if ($free -lt $warn) { "$free GB | color=#FF453A" } else { "$free GB" }
'---'
foreach ($x in $d) {
    $n = $x.Name.TrimEnd('\')
    '{0}  剩余 {1:N0} / {2:N0} GB | open={0}\' -f $n, ($x.AvailableFreeSpace / 1GB), ($x.TotalSize / 1GB)
}
