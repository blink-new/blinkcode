param([int]$id)
$all = Get-CimInstance Win32_Process
"PROBE processes (id, parent, name, threads, handles, started, command line)"
$all | Where-Object { $_.Name -match 'blinkcode|mcp_test|tool_list|conhost|WerFault|git' } | Sort-Object CreationDate |
  ForEach-Object { $c = "$($_.CommandLine)"; "{0} {1} {2} {3} {4} {5:HH:mm:ss.fff} {6}" -f $_.ProcessId, $_.ParentProcessId, $_.Name, $_.ThreadCount, $_.HandleCount, $_.CreationDate, $c.Substring(0, [Math]::Min(150, $c.Length)) }
"PROBE of ours: " + (@($all | Where-Object { $_.ProcessId -eq $id }).Count) + " alive; its children: " + (@($all | Where-Object { $_.ParentProcessId -eq $id }).Count)
$cdb = "C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe"
if (-not (Test-Path $cdb)) { "PROBE no cdb" }
elseif ($all | Where-Object { $_.ProcessId -eq $id }) { "PROBE stacks"; & $cdb -pv -p $id -c ".lines; ~*k 40; q" 2>&1 | Select-Object -First 1500 }
$kids = $all | Where-Object { $_.ParentProcessId -eq $id } | Select-Object -First 2
foreach ($kid in $kids) { "PROBE stacks of child $($kid.ProcessId)"; & $cdb -pv -p $kid.ProcessId -c "~*k 25; q" 2>&1 | Select-Object -First 120 }
if (Test-Path "$env:RUNNER_TEMP\handle64.exe") { "PROBE pipes"; & "$env:RUNNER_TEMP\handle64.exe" -accepteula -nobanner -a rust_anonymous 2>&1 | Select-Object -First 400 }
