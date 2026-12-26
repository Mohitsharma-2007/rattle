# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
#
# build_check.ps1: tests `rattle.exe build --unproved --target x86_64-windows`, with --baseline and with -O3. Windows PowerShell 5.1.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File build_check.ps1 [-Build DIR] [-Programs DIR] [-Library DIR]
#              [-Work DIR] [-Plant NAME]
#
# DIR of -Build holds rattle.exe, rattle_host.dll and std\ (what bootstrap/windows.sh writes in build/windows). DIR of -Programs holds
# one folder per program, each with main.rt and expected.txt (what tests/windows/compiler/reference.sh writes as progs\). DIR of
# -Library holds the library's sources, NAME\src\lib.rt (what reference.sh writes as lib\, and the default is the lib\ beside -Programs):
# only step 8 reads them. Each step prints one line. The exit code is the number of the first step that failed, 0 if none.
# Step 8 needs about 9 GB of memory that Windows can still promise (commit), since -O3 reserves its tables first.
# Each run keeps its results in a fresh directory under -Work.
# -Plant NAME breaks the test on purpose, so that a step that stays green is seen: expected (a wrong expected.txt: step 1), same (the
# second build gets another source: step 2), syntax (the broken source is made valid: step 4), running (the program has stopped when it
# is built over, so the build goes through: step 5), optimized (a wrong expected.txt: step 8), level (step 8 builds with --baseline
# in place of -O3).
param(
    [string]$Build = '.',
    [string]$Programs = '.\progs',
    [string]$Library = '',
    [string]$Work = '.\work',
    [string]$Plant = ''
)
$ErrorActionPreference = 'Continue'
$rattle = (Resolve-Path (Join-Path $Build 'rattle.exe')).Path
$std = (Resolve-Path (Join-Path $Build 'std')).Path
$programs = (Resolve-Path $Programs).Path
if ($Library -eq '') { $Library = Join-Path (Split-Path $programs) 'lib' }
$parent = New-Item -ItemType Directory -Force -Path $Work -ErrorAction Stop
$work = (New-Item -ItemType Directory -Path $parent.FullName -Name ([IO.Path]::GetRandomFileName()) -ErrorAction Stop).FullName
$first = 0
$names = 'core', 'os', 'access', 'heap', 'global', 'alloc', 'std'
$libraries = $names -join ','

# The standard library as built crates: a crate that `build` finds beside its .rti has a .rtc (layouts) and a .rto (code).
$lib = Join-Path $work 'std'
New-Item -ItemType Directory -Force $lib | Out-Null
foreach ($n in $names) {
    Copy-Item "$std\$n.interface" "$lib\$n.rti"
    Copy-Item "$std\$n.codegen-interface" "$lib\$n.rtc"
    Copy-Item "$std\$n.object" "$lib\$n.rto"
}
$built = @($names | ForEach-Object { "$_=$lib\$_.rti" })

function Build([string]$name, [string]$source, [string]$out, [string[]]$more, [string]$level = '--baseline') {
    # Runs `rattle.exe build`; returns the exit code and what it printed.
    $arguments = @('build', '--unproved', $level, '--target', 'x86_64-windows', '--library-crates', $libraries,
        '--crate-name', $name, '--output', $out) + $more + $built + @("$name=$source," + $libraries)
    $text = & $rattle @arguments 2>&1 | Out-String
    return @{ Code = $LASTEXITCODE; Text = $text }
}
function Step([int]$number, [string]$name, [scriptblock]$body) {
    $detail = ''
    try { $detail = & $body } catch { $detail = "exception: $_" }
    if ([string]::IsNullOrEmpty($detail)) {
        '{0} ok   {1}' -f $number, $name
    } else {
        '{0} FAIL {1}: {2}' -f $number, $name, $detail
        if ($script:first -eq 0) { $script:first = $number }
    }
}
function Sha([string]$file) { return (Get-FileHash $file -Algorithm SHA256).Hash.ToLower() }
# Each body returns '' if the step is right and the reason if not.

$out = Join-Path $work 'out'
New-Item -ItemType Directory -Force $out | Out-Null
$all = @(Get-ChildItem $programs -Directory)

# 1: every program builds, runs, and prints what expected.txt says; the build says that nothing was proved.
Step 1 "the $($all.Count) programs build, run and print what expected.txt says" {
    if ($all.Count -ne 8) { return "there are $($all.Count) programs, not 8" }
    $bad = @()
    foreach ($p in $all) {
        $n = $p.Name
        $r = Build 'app' "$($p.FullName)\main.rt" "$out\$n.exe" @()
        if ($r.Code -ne 0) { $bad += "$n build exit $($r.Code): $($r.Text.Trim())"; continue }
        if ($r.Text -notmatch 'nothing models Windows, so nothing about this program is proved') { $bad += "${n}: the build did not say that nothing is proved: $($r.Text.Trim())"; continue }
        $got = & "$out\$n.exe" 2>&1 | Out-String
        $code = $LASTEXITCODE
        $want = [IO.File]::ReadAllText("$($p.FullName)\expected.txt")
        if ($Plant -eq 'expected' -and $n -eq 'bank') { $want = $want + 'x' }
        if ($code -ne 0) { $bad += "$n ran with exit $code" }
        elseif ($got.Replace("`r`n", "`n") -ne $want.Replace("`r`n", "`n")) { $bad += "$n printed other text" }
    }
    if ($bad.Count -gt 0) { return ($bad -join '; ') }
    ''
}

# 2: the same source again gives the same file, byte for byte, and leaves no .partial file.
Step 2 'a second build of the same source writes the same bytes' {
    $p = $all[0]
    $a = Join-Path $work 'again'
    New-Item -ItemType Directory -Force $a | Out-Null
    $r = Build 'app' "$($p.FullName)\main.rt" "$a\x.exe" @()
    if ($r.Code -ne 0) { return "first build exit $($r.Code): $($r.Text.Trim())" }
    $before = Sha "$a\x.exe"
    $again = $p; if ($Plant -eq 'same') { $again = $all[1] }
    $r = Build 'app' "$($again.FullName)\main.rt" "$a\x.exe" @()
    if ($r.Code -ne 0) { return "second build exit $($r.Code): $($r.Text.Trim())" }
    if ((Sha "$a\x.exe") -ne $before) { return 'the second build wrote other bytes' }
    if ((Sha "$a\x.exe") -ne (Sha "$out\$($p.Name).exe")) { return 'the file is not the first step''s' }
    $left = @(Get-ChildItem $a -Filter '*.partial')
    if ($left.Count -gt 0) { return "left $($left.Count) partial file(s)" }
    ''
}

# 3: one changed file gives a program that behaves as the new source says, and the old built crates are not touched.
Step 3 'a source with one line changed builds a program that prints the new line' {
    $p = Join-Path $work 'changed'
    New-Item -ItemType Directory -Force $p | Out-Null
    Set-Content -Encoding ASCII "$p\main.rt" "#![dialect(Rust)]`nfn main() { println!(`"one`"); }"
    $before = @($names | ForEach-Object { Sha "$lib\$_.rto" })
    $r = Build 'app' "$p\main.rt" "$p\a.exe" @()
    if ($r.Code -ne 0) { return "build exit $($r.Code): $($r.Text.Trim())" }
    if ((& "$p\a.exe" 2>&1 | Out-String).Trim() -ne 'one') { return 'the first program did not print one' }
    Set-Content -Encoding ASCII "$p\main.rt" "#![dialect(Rust)]`nfn main() { println!(`"two`"); }"
    $r = Build 'app' "$p\main.rt" "$p\a.exe" @()
    if ($r.Code -ne 0) { return "second build exit $($r.Code): $($r.Text.Trim())" }
    if ((& "$p\a.exe" 2>&1 | Out-String).Trim() -ne 'two') { return 'the program did not print two' }
    $after = @($names | ForEach-Object { Sha "$lib\$_.rto" })
    if ((Compare-Object $before $after).Count -ne 0) { return 'a built crate''s file changed' }
    ''
}

# 4: an error in the source: exit 1, a message with the line and the column, and no executable: the old one is removed first.
Step 4 'an error in the source: exit 1, its place in the message, no file left' {
    $p = Join-Path $work 'broken'
    New-Item -ItemType Directory -Force $p | Out-Null
    $broken = "#![dialect(Rust)]`nfn main() {`n    let x: u8 = ;`n}"
    if ($Plant -eq 'syntax') { $broken = "#![dialect(Rust)]`nfn main() { }" }
    Set-Content -Encoding ASCII "$p\main.rt" $broken
    $r = Build 'app' "$p\main.rt" "$p\b.exe" @()
    if ($r.Code -ne 1) { return "exit $($r.Code), not 1: $($r.Text.Trim())" }
    if ($r.Text -notmatch 'error') { return "no error in: $($r.Text.Trim())" }
    if ($r.Text -notmatch '3:') { return "the message names no line 3: $($r.Text.Trim())" }
    if (Test-Path "$p\b.exe") { return 'b.exe was written' }
    if (@(Get-ChildItem $p -Filter '*.partial').Count -gt 0) { return 'a partial file is left' }
    # A good build first, so that an old b.exe is there when the broken one runs over it.
    Set-Content -Encoding ASCII "$p\main.rt" "#![dialect(Rust)]`nfn main() { }"
    $r = Build 'app' "$p\main.rt" "$p\b.exe" @()
    if ($r.Code -ne 0) { return "the good build exit $($r.Code)" }
    if (-not (Test-Path "$p\b.exe")) { return "the good build wrote no b.exe: $($r.Text.Trim())" }
    Set-Content -Encoding ASCII "$p\main.rt" "#![dialect(Rust)]`nfn main() {`n    let x: u8 = ;`n}"
    $r = Build 'app' "$p\main.rt" "$p\b.exe" @()
    if ($r.Code -eq 0 -and $Plant -ne 'syntax') { return 'the broken source built' }
    # Every step removes its old output before it reads a source, so that a stale file can't pass for a new one (as on Linux).
    if ($Plant -ne 'syntax' -and (Test-Path "$p\b.exe")) { return 'the old b.exe was left, so a failed build looks like a good one' }
    ''
}

# 5: the program is still running when it is built again. Windows will not remove a running file, so the build stops before it
# reads a source, with a message that names the file. The running program goes on, its file stays as it was, and nothing else is touched.
Step 5 'building over a program that still runs: an error, the old file and the other files untouched' {
    $p = Join-Path $work 'running'
    New-Item -ItemType Directory -Force $p | Out-Null
    Set-Content -Encoding ASCII "$p\main.rt" "#![dialect(Rust)]`nfn main() { loop { std::thread::sleep(std::time::Duration::from_millis(100)); } }"
    $r = Build 'app' "$p\main.rt" "$p\r.exe" @()
    if ($r.Code -ne 0) { return "build exit $($r.Code): $($r.Text.Trim())" }
    $old = Sha "$p\r.exe"
    Set-Content -Encoding ASCII "$p\other.txt" 'keep'
    $proc = Start-Process -FilePath "$p\r.exe" -PassThru -WindowStyle Hidden
    try {
        Start-Sleep -Milliseconds 500
        if ($proc.HasExited) { return 'the program did not keep running' }
        if ($Plant -eq 'running') { Stop-Process -Id $proc.Id -Force; $proc.WaitForExit() }
        $r = Build 'app' "$p\main.rt" "$p\r.exe" @()
        if ($r.Code -eq 0) { return 'the build over a running program said it was done' }
        if ($r.Text -notmatch 'r.exe') { return "the message does not name the file: $($r.Text.Trim())" }
        if ($proc.HasExited) { return 'the running program was stopped' }
        if ((Sha "$p\r.exe") -ne $old) { return 'the running program''s file changed' }
        if (@(Get-ChildItem $p -Filter '*.partial').Count -gt 0) { return 'a partial file is left' }
        if ((Get-Content "$p\other.txt") -ne 'keep') { return 'another file changed' }
    } finally {
        if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
    }
    # Once it has stopped, the same build goes through.
    $r = Build 'app' "$p\main.rt" "$p\r.exe" @()
    if ($r.Code -ne 0) { return "the build after it stopped exit $($r.Code): $($r.Text.Trim())" }
    ''
}

# 6: what the other options do for Windows. Each has to be refused for its own reason: a build that only lacks a file fails as well.
Step 6 'a dev build, --incremental, and a build with no --unproved are refused, each with its reason' {
    $p = $all[0]
    $cases = @(
        @{ Options = @('--unproved'); Reason = 'a dev build makes no code for Windows' },
        @{ Options = @('--unproved', '--baseline', '--incremental'); Reason = 'takes neither `--incremental` nor `--watch`' },
        @{ Options = @('--unproved', '-O3', '--incremental'); Reason = 'takes neither `--incremental` nor `--watch`' },
        @{ Options = @('--baseline'); Reason = 'it needs `--unproved`' },
        @{ Options = @('-O3'); Reason = 'it needs `--unproved`' }
    )
    foreach ($case in $cases) {
        $shown = $case.Options -join ' '
        $arguments = @('build', '--target', 'x86_64-windows', '--library-crates', $libraries, '--crate-name', 'app',
            '--output', "$work\no.exe") + $case.Options + $built + @("app=$($p.FullName)\main.rt," + $libraries)
        # The width keeps PowerShell from breaking the message into lines.
        $text = & $rattle @arguments 2>&1 | Out-String -Width 4096
        if ($LASTEXITCODE -eq 0) { return "accepted: $shown" }
        if (Test-Path "$work\no.exe") { return "wrote a file for: $shown" }
        if (-not $text.Contains($case.Reason)) { return "refused for another reason: ${shown}: $($text.Trim())" }
    }
    ''
}
# 7: `build` takes the host DLL as `--image` for Windows, as `link` does: a program that calls no function of it still builds and runs.
Step 7 'a build with --image FILE.dll builds a program that runs' {
    $dll = Join-Path (Split-Path $rattle) 'rattle_host.dll'
    if (-not (Test-Path $dll)) { return "no rattle_host.dll beside rattle.exe" }
    $p = $all[0]
    $r = Build 'app' "$($p.FullName)\main.rt" "$out\image.exe" @('--image', $dll)
    if ($r.Code -ne 0) { return "build exit $($r.Code): $($r.Text.Trim())" }
    $got = & "$out\image.exe" 2>&1 | Out-String
    $want = [IO.File]::ReadAllText("$($p.FullName)\expected.txt")
    if ($got.Replace("`r`n", "`n") -ne $want.Replace("`r`n", "`n")) { return 'the program printed other text' }
    ''
}

# 8: -O3. It reads a built crate's bodies (.rtb), which std\ lacks, so rattle.exe first makes them from the library's sources. Then
# every program is built with --whole-program, and the first one also with every crate compiled by itself, which takes longer. The
# builds run one after another, since each reserves the memory for its tables. A file with step 1's bytes was not optimized.
Step 8 "with -O3 the $($all.Count) programs build, run and print what expected.txt says" {
    if ($all.Count -eq 0) { return 'there are no programs' }
    $below = @{ core = @(); global = @('core'); os = @('core'); access = @('core', 'os'); heap = @('core', 'access', 'os')
        alloc = @('core', 'global'); std = @('core', 'access', 'alloc', 'global', 'heap', 'os') }
    $jobs = @()
    foreach ($n in $names) {
        $source = Join-Path $Library "$n\src\lib.rt"
        if (-not (Test-Path $source)) { return "no $source (-Library DIR)" }
        $arguments = @('bodies', '--target', 'x86_64-windows', '--library-crates', $libraries, '--crate-name', $n, '--output', "$lib\$n.rtb")
        foreach ($d in $below[$n]) { $arguments += '--interface', "$std\$d.interface", '--codegen-interface', "$std\$d.codegen-interface" }
        $arguments += (Resolve-Path $source).Path
        # These need no file of one another, so they run at the same time.
        $jobs += Start-Job -ArgumentList $rattle, $arguments { param($program, $list) & $program @list 2>&1 | Out-String }
    }
    $text = $jobs | Wait-Job | Receive-Job | Out-String
    $jobs | Remove-Job
    foreach ($n in $names) { if (-not (Test-Path "$lib\$n.rtb")) { return "no bodies of ${n}: $($text.Trim())" } }

    $level = '-O3'
    $cases = @($all | ForEach-Object { @{ Program = $_; File = "$out\$($_.Name).whole.exe"; More = @('--whole-program') } })
    $cases += @{ Program = $all[0]; File = "$out\$($all[0].Name).o3.exe"; More = @() }
    if ($Plant -eq 'level') { $level = '--baseline'; $cases = @($cases[-1]) }
    $bad = @()
    foreach ($case in $cases) {
        $n = $case.Program.Name
        $shown = (@($n, $level) + $case.More) -join ' '
        $r = Build 'app' "$($case.Program.FullName)\main.rt" $case.File $case.More $level
        if ($r.Code -ne 0) { $bad += "$shown build exit $($r.Code): $($r.Text.Trim())"; continue }
        if ($r.Text -notmatch 'nothing models Windows, so nothing about this program is proved') { $bad += "${shown}: the build did not say that nothing is proved: $($r.Text.Trim())"; continue }
        if ((Sha $case.File) -eq (Sha "$out\$n.exe")) { $bad += "${shown}: the file is the one that --baseline gives" }
        $got = & $case.File 2>&1 | Out-String
        $code = $LASTEXITCODE
        $want = [IO.File]::ReadAllText("$($case.Program.FullName)\expected.txt")
        if ($Plant -eq 'optimized' -and $n -eq 'bank') { $want = $want + 'x' }
        if ($code -ne 0) { $bad += "$shown ran with exit $code" }
        elseif ($got.Replace("`r`n", "`n") -ne $want.Replace("`r`n", "`n")) { $bad += "$shown printed other text" }
    }
    if ($bad.Count -gt 0) { return ($bad -join '; ') }
    ''
}

exit $first
