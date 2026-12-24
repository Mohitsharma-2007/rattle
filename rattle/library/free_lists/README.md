# free_lists

A small allocator that a program can set as its global one. `std` uses it for WebAssembly, where the allocator is part
of what a page loads. It needs only `core` and `bump`.

- **A block has room for a power of two of bytes,** at least 16, so up to half of it may go unused.
- **Freeing puts the block on a list of the thread that frees it,** one list for each room. Allocating takes the first
  one from there. So any thread may free any block, and neither ever waits for another thread.
- **An empty list means a new block from `bump`.** No block is split, joined with another, or given back to the host,
  so a program holds the most that it ever had live of each room.
- **An alignment over 16 has lists of its own,** since the other blocks may not suit it.

`heap` is faster where threads share blocks, wastes less, and gives memory back. It has more than ten times the code.
