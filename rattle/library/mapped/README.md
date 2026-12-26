# mapped

An allocator that gives each block pages of its own from the host. It needs only `core`.

- **Freeing unmaps the pages** at once, so a large buffer gives its memory back as soon as it is dropped.
- **A block starts as zeros,** and the host may wait until a page is touched before it finds memory for it.
- **A block takes whole pages,** and each call asks the host. Use it for a few large blocks, not for many small ones.
- **An alignment over 4096 is refused** with an `AllocError`, as is a size that the host refuses.
