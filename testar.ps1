# -Internet inclui os testes que falam com os servidores de verdade.
# -Release testa o programa final em vez do de desenvolvimento.
param([switch]$Internet, [switch]$Release)
# Compila uma vez e roda em paralelo: testes unitários, telas em PNG, autoteste e ataques invisíveis.
# Não abre nenhuma janela na sua tela.
Set-Location $PSScriptRoot
(Get-Process -Id $PID).PriorityClass = 'BelowNormal'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$clock = [Diagnostics.Stopwatch]::StartNew()
$log = cmd /c "cargo build $(if ($Release) { '--release' }) -j 6 --color never 2>&1 && cargo test --no-run -j 6 --color never 2>&1"
$built = $LASTEXITCODE
$show = $false
$log | ForEach-Object { if ($_ -match '^(error|warning)') { $show = $_ -notmatch 'generated \d+ warn' }; if ($show) { $_ } } | Select-Object -First 120
if ($built -ne 0) { exit 1 }
$unit = ($log | Select-String 'Executable .*\((.+\.exe)\)').Matches[-1].Groups[1].Value
$app = "$PWD\target\$(if ($Release) { 'release' } else { 'debug' })\rovy.exe"
# DLLs e programas falsos ao lado do .exe: se algum for usado no lugar do verdadeiro, ele nem abre.
$trap = Join-Path $env:TEMP "rovy-isca-$PID"
$null = New-Item -ItemType Directory $trap
Copy-Item $app "$trap\isca.exe"
foreach ($f in Get-Content iscas.txt) { Set-Content "$trap\$f" 'nao sou uma dll' }
Set-Content "$trap\cmd.exe" 'nao sou um programa'
$list = @(@('unitarios', "$PWD\$unit", ''), @('telas', $app, '--render render', '1/3'), @('telas', $app, '--render render', '2/3'), @('telas', $app, '--render render', '3/3'), @('autoteste', $app, '--selftest'), @('ataque', "$trap\isca.exe", '--ataque'))
if ($Internet) { $list += , @('internet', "$PWD\$unit", '--ignored --test-threads 1') }
$telas = @()
$runs = $list | ForEach-Object {
    # o ataque mede ritmo: espera as telas, que ocupam a placa de vídeo
    if ($_[0] -eq 'ataque') { $telas | ForEach-Object { $null = $_.WaitForExit(60000) } }
    $i = New-Object Diagnostics.ProcessStartInfo $_[1], $_[2]
    $i.UseShellExecute = $false; $i.CreateNoWindow = $true; $i.WorkingDirectory = "$PWD"
    $i.RedirectStandardOutput = $true; $i.RedirectStandardError = $true; $i.StandardOutputEncoding = [Text.Encoding]::UTF8
    if ($_[3]) { $i.EnvironmentVariables['ROVY_TEMAS'] = $_[3] }
    $p = [Diagnostics.Process]::Start($i)
    if ($_[0] -eq 'telas') { $telas += $p }
    @{ n = $_[0]; p = $p; o = $p.StandardOutput.ReadToEndAsync(); e = $p.StandardError.ReadToEndAsync() }
}
$bad = 0
foreach ($r in $runs) {
    if (-not $r.p.WaitForExit(120000)) { $r.p.Kill(); "$($r.n): passou do tempo" }
    if ($r.p.ExitCode -ne 0) { $bad = 1 }
    "== $($r.n): saida $($r.p.ExitCode)"
    ($r.o.Result + $r.e.Result) -split "`r?`n" | Where-Object { $_ -match 'FALHOU|FAILED|pior volta|golpes|panicked|falha|erro|result|tudo certo|assert|left:|right:' }
}
Remove-Item -Recurse -Force $trap
"$([int]$clock.Elapsed.TotalSeconds) s"
exit $bad
