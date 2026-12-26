# What the model leaves out

## Not said

A proof on this model can't use these. A program may still do them.

| Subject | What is missing |
|---|---|
| Files, pipes, the console | What they hold. A read may give any bytes and any count up to the one asked for. `WriteFile` followed by `ReadFile` says nothing of the bytes |
| Sockets | Addresses, connections and what was sent. No order between `bind`, `listen` and `accept` is asked or promised |
| Paths | Whether a file exists, and what a name means |
| Rights | A file that was opened to read may be passed to `WriteFile`. The call may fail |
| Clocks | How long a tick or a wait is, and that `QueryPerformanceCounter` moves on. The system time may be anything |
| Waits | That a wait on a thread returns only after the thread has left, or that a wake reaches a waiter. The word of `WaitOnAddress` is not compared |
| Threads | Which handle belongs to which thread, and the thread's exit code |
| Errors | Which code a failure gives. That it is not zero is all that is known |
| Progress | That a call returns |
| Processors | That the two masks of `GetProcessAffinityMask` hold together |
| Structs | Fields of what a call fills, beyond its size: `BY_HANDLE_FILE_INFORMATION`, the adapters, `FIXED_INFO`, reparse data. The adapters' list holds pointers into the buffer, and the model does not say that they stay in it |
| Memory protection | `VirtualAlloc` is covered for `MEM_RESERVE` and `MEM_COMMIT` with `PAGE_READWRITE` only, as the runtime calls it |

## Not covered

The answer is `undefined` for these, so nothing is claimed after them.

- A value of a parameter that the row does not list. The rows are meant to list what `std` and the runtime pass, and little more.
- Overlapped input and output on a handle that was opened for it. `OVERLAPPED` is there for its offset alone, and the rows of `CreateFileW` and `ReOpenFile` refuse `FILE_FLAG_OVERLAPPED`: Windows could then use a buffer after the call has returned.
- Closing a handle or socket while another thread's call uses it. Windows allows it.
- A second close of a handle whose close failed.
- The last `WSACleanup` while a socket is open or a call of Winsock runs.
- `VirtualFree` of an address in no mapping, even where the call would only fail.

## Not here

- Exceptions, `SEH`, the loader (`LoadLibraryExW`, `GetProcAddress`), DLLs' start code and thread-local storage (`TlsAlloc`, `TlsGetValue`, `TlsSetValue`).
- Callbacks: `EnumSystemLocalesEx` calls a program function inside the call, and `SetConsoleCtrlHandler` registers one that
  Windows runs on a thread it starts. The model has no callback, and threads that Windows itself starts are not in it.
- Copying a file in one call: `CopyFileExW` can also call a program function as it goes. `std` passes none.
- Another standard stream: `SetStdHandle` changes what `GetStdHandle` gives, and in the model that answer stays the same.
- A second handle for a socket: `WSADuplicateSocketW` describes a socket and `WSASocketW` opens it again. The model does not
  tie the two calls.
- Console control events: `GenerateConsoleCtrlEvent` sends one, and the model does not cover them.
- A thread's exit code: `GetExitCodeThread` gives one, and the model does not keep exit codes.
- Stacks: their size, their guard page and what happens at their end.
- The instructions between the calls. Joining this model to `../../../x86-model` is step 5 of the RFC, and so is the entry for the threat model.
- Starting other processes. `std` has no such function on Windows yet.
- ARM64 Windows.
