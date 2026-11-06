# Ends console hosts whose parent process has already exited, and only those: each
# one left behind can use a full CPU core and skews every timing. A parent created
# after the host is a reused PID, so that parent counts as gone. Run with -List to
# see what would be ended without ending anything.
param([switch]$List)

$processes = @(Get-CimInstance Win32_Process)
$byId = @{}
foreach ($process in $processes) { $byId[[int]$process.ProcessId] = $process }

$found = 0
foreach ($console in $processes | Where-Object { $_.Name -in 'conhost.exe', 'OpenConsole.exe' }) {
    $parent = $byId[[int]$console.ParentProcessId]
    if ($parent -and $parent.CreationDate -le $console.CreationDate) { continue }
    if ($List) {
        Write-Output "Orphan: $($console.Name) $($console.ProcessId)"
    } else {
        try {
            Stop-Process -Id $console.ProcessId -Force -ErrorAction Stop
            Write-Output "Ended: $($console.Name) $($console.ProcessId)"
        } catch {
            continue
        }
    }
    $found++
}
Write-Output "Orphaned console hosts: $found"
