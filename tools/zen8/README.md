# 8-bit counting test (AMD Zen 3 / 4 / 5)

A 20-minute test of the 8-bit counting sort: whether u32 counters are faster than
u16 counters on this CPU (they are on Zen 2), and the sign of `i8` read from the
table instead of every key. It needs Rust (stable, https://rustup.rs) and git.
Close other heavy applications, keep the laptop plugged in.

Linux / macOS / WSL:

```sh
git clone -b zen_8bit_test https://github.com/lakwet/voracious_sort.git
cd voracious_sort && bash tools/zen8/run.sh
```

Windows (PowerShell):

```powershell
git clone -b zen_8bit_test https://github.com/lakwet/voracious_sort.git
cd voracious_sort; powershell -ExecutionPolicy Bypass -File tools\zen8\run.ps1
```

Send back the file it writes: `zen8-result.txt` (CPU name, then the timings).
Nothing else is read or sent.
