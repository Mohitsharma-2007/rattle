-- Copyright 2026 Open Rattle contributors
-- SPDX-License-Identifier: Apache-2.0

/-! The functions of Windows that a Rattle program can reach. The list is closed: it is
`KNOWN_IMPORTS` of `rattle/compiler/backend/abi/ffi/foreign/src/windows/known_imports.rt` (what `std` declares) and
the two lists of `routines.rt` (what the runtime calls). `../docs/check_imports.py` compares them. -/

namespace WinUser

inductive Dll
  | kernel32
  /-- `api-ms-win-core-synch-l1-2-0.dll`. -/
  | synch
  | ws2_32
  | iphlpapi
  | bcryptprimitives
  deriving DecidableEq, Repr

inductive Api
  -- What the runtime calls (some of these are called by `std` too).
  | TerminateProcess | GetStdHandle | WriteFile | VirtualAlloc | VirtualFree | SetErrorMode
  | CreateThread | CloseHandle | SwitchToThread | GetLastError
  | WaitOnAddress | WakeByAddressSingle | WakeByAddressAll
  -- The process, its arguments and its environment.
  | ExitProcess | GetCurrentProcess | GetCurrentProcessId | SetLastError | GetModuleFileNameW
  | GetCommandLineW | GetEnvironmentStringsW | FreeEnvironmentStringsW
  -- Waiting, handles, processors, time.
  | Sleep | WaitForSingleObject | GetHandleInformation | SetHandleInformation
  | GetActiveProcessorCount | GetProcessAffinityMask | CompareStringOrdinal
  | QueryPerformanceCounter | QueryPerformanceFrequency | GetSystemTimePreciseAsFileTime
  | CreateWaitableTimerExW | SetWaitableTimerEx
  -- The console and files.
  | GetConsoleMode | WriteConsoleW | ReadConsoleW | GetFileType | CreateFileW | ReOpenFile
  | ReadFile | FlushFileBuffers | SetFilePointerEx | GetFileSizeEx | GetFileInformationByHandle
  | GetFileInformationByHandleEx | SetFileInformationByHandle | GetFileAttributesW
  | SetFileAttributesW | SetFileTime | LockFileEx | UnlockFileEx
  -- Names and folders.
  | CreateDirectoryW | MoveFileExW | CreateHardLinkW | CreateSymbolicLinkW | DeviceIoControl
  | GetCurrentDirectoryW | SetCurrentDirectoryW | GetFullPathNameW | GetFinalPathNameByHandleW
  | GetTempPathW | GetSystemDirectoryW | CreatePipe | DuplicateHandle
  -- Sockets.
  | WSAStartup | WSACleanup | WSAGetLastError | WSASocketW | closesocket | bind | listen | accept
  | connect | shutdown | send | recv | sendto | recvfrom | getsockname | getpeername
  | setsockopt | getsockopt | ioctlsocket | WSAIoctl | WSAPoll
  -- Network settings and random bytes.
  | GetNetworkParams | GetAdaptersAddresses | ProcessPrng
  deriving DecidableEq, Repr

end WinUser
