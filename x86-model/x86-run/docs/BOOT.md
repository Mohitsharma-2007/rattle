# Booting a kernel

`x86-run --boot KERNEL` runs the whole machine of `../../x86`, from reset. The kernel is a 64-bit Linux `vmlinux` or `bzImage`. `../../x86-examples/linux` builds Linux 7.0, the version tested. This booted guest kernel is independent of the Linux 6.18 behavior modeled by `../../x86-user`. Linux 6.12 and 7.2 also boot with its configuration. 5.10 does not, since it reads the APIC through memory. 6.6 stops when it disables caches; `nopat` avoids that. `--append earlycon=uart8250,io,0x3f8` shows early failures.

The console is standard input and output. `--steps` or, on a terminal, Ctrl-] ends the run with status 0; after a kill, `stty sane` restores the terminal. `--steps` counts instructions, so it does not end a run that waits in HLT for a timer interrupt which CR8 holds back. From a file or pipe, a line is typed whenever the machine waits for an interrupt from the serial port and has been quiet for a second of its time, and such a run repeats exactly. The run also ends:

- with status 0 when all processors halt and no device or unmasked timer is left to wake one, as after `poweroff`;
- with status 1 at a triple fault on any processor, as after `reboot` or a panic (not in a VMX guest while others run);
- with status 125 when a processor is stuck, or the arguments or files are wrong.

## The board

| Part | File | What it is |
|---|---|---|
| Processors | `X86Run/Boot/Board`, `X86Run/Boot/Vmcs` | A subset of Sapphire Rapids with VMX or of Zen 4 with SVM: the features and the few platform MSRs listed there. Among those left out are memory-type ranges, machine checks, counters, power and speculation controls, threads, five-level paging, AMX, fast strings, MWAIT, INVLPGB and AVIC |
| Firmware and loader | `X86Run/Boot/Image` | 23 instructions at the reset address; the kernel, its parameters, page tables, descriptors and a table of processors are in memory at reset |
| Devices | `X86Run/Boot/Devices` | An 8259 interrupt controller, an 8254 timer and a 16550 serial port |
| Schedule | `X86Run/Boot/Turn` | Processors take turns of up to 200 instructions, and stores leave their buffer by the end of a turn |

The model has no device memory, so the board has no I/O APIC, and the firmware turns on x2APIC mode, whose registers are MSRs. It leaves RSP at 0. The kernel gets the options `console=ttyS0 noapic reboot=t panic=-1`, and with `--amd` one that skips a read of the chipset, which would be stuck.

An instruction takes one tick of a 100 MHz clock. The clock jumps ahead when it is read and while all processors wait. Each round of a repeated string instruction and each try to deliver an interrupt counts as an instruction.

## Engines

By default `X86Run/Fast/` takes the common steps, many at once. It caches decoded instructions and translations, and uses the model's own definitions of instructions. With `--interpreter` every step of a processor is one call of the model's interpreter, which is over 10 times slower.

## What is proved

- `run` in `X86Run/Boot/Main` holds a value of type `Reached`: a state that `x86 cfg` and the devices reach together (`Wired` in `X86Run/Boot/Turn`) from `Machine.reset`, with the memory that `X86Run/Boot/Image` describes. In that run port accesses and external interrupts are those of `X86Run/Boot/Devices`, devices do nothing else, and the serial port holds all the output.
- The configuration is `Config.Exact` for the measured family, and on Intel `Config.ValidVmx`, given a check at the start (`Board.exact`). No real system has just this configuration.

A run takes no optional choice and answers 0 where any number is allowed, apart from port reads, random draws and the microcode revision, so it says nothing about other runs. Some runs of Linux on this board get stuck or fail to start a processor, because it patches code that other processors run and starts processors in ways that need more than `../../x86/docs/CLAIM.md` promises.

## What is trusted or assumed

- `X86Run/Boot/Devices` and `X86Run/Boot/Image`, to act as a real board and loader do. The proof leaves open the clocks, the count of instructions, what is typed, and which processor gets an interrupt from the 8259, even one whose LINT0 pin is masked. `X86Run/Boot/Turn` is trusted with these.
- `X86Run/Boot/Main`, to pass input on, print new output once and report how the run ended.
- Lean's compiler and run time. The host shim is not used.
- Unlike on real boards, caches are on at reset, and the firmware and all of the first megabyte are RAM.
