# 8-bit counting test (Windows): u16 vs u32 counters, sign of i8 on the table (columns v2, v2eq1536,
# v2eq2048, v2eq2560), against blazing and std; cold, fresh pages, 5 repetitions; pinned to the first core.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..\bench-vora")
$out = (Join-Path (Resolve-Path "..") "zen8-result.txt")
"== cpu" | Out-File -Encoding utf8 $out
(Get-CimInstance Win32_Processor | Select-Object -ExpandProperty Name) | Out-File -Encoding utf8 -Append $out
cargo build -q --release --example ab_u32 --features ab
$b = (Resolve-Path "target\release\examples\ab_u32.exe").Path
$m = "v2,v2eq1536,v2eq2048,v2eq2560"
foreach ($t in "u8", "i8") {
    $env:T = $t; $env:CHECK = "1"; $env:TOTAL = "200000"; $env:REPS = "1"; $env:SORTS = $m
    $env:DOM_SIZES = "33,1000,65535,65536"
    & $b 2>&1 | Out-File -Encoding utf8 -Append $out
    Remove-Item Env:CHECK, Env:TOTAL
    "== $t" | Out-File -Encoding utf8 -Append $out
    $env:COLD = "1"; $env:FRESH = "1"; $env:REPS = "5"; $env:SORTS = "$m,blz,std"
    $env:DOM_SIZES = "500,1000,5000,10000,20000,50000,65535,80000,100000,1000000"
    $p = Start-Process -FilePath $b -NoNewWindow -PassThru -RedirectStandardOutput "$out.tmp"
    $p.ProcessorAffinity = 1
    $p.WaitForExit()
    Get-Content "$out.tmp" | Out-File -Encoding utf8 -Append $out
    Remove-Item "$out.tmp", Env:COLD, Env:FRESH
}
"done: $out"
