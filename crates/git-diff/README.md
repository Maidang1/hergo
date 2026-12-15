# herdr-git-diff

`list(directory).await` compares the working tree with a pinned HEAD, including
staged, unstaged, and untracked changes. `log(directory).await` returns at most
100 commits without GPG verification. `list_commit(directory, full_hash).await`
compares that commit with its first parent (or an empty tree for a root commit).
Use `changes.request(file)` and `read(&request).await` for a bounded preview.
All Git commands are local and read-only, ignore inherited `GIT_*` overrides,
and disable external diff programs and text conversion.

`build_diff(text).await` produces `Unified` and `Split` models with line numbers,
change kinds, and missing-final-newline flags. It runs layout on a blocking
worker. `highlight(path, text, theme).await` similarly uses syntect on a worker;
its old/new line spans map to the models through their one-based line numbers.
`Search::new(query, options)` searches either layout, returning UTF-8 byte ranges
and wraparound navigation. It supports literal/regex and smart/sensitive/
insensitive case modes, plus changed-lines-only filtering.

Bounds are explicit: 1 MiB per text side, 4 MiB per command output stream,
100,000 combined source lines, and 10,000 search matches. Larger tracked files
fall back to a bounded Git patch. Binary, non-UTF-8, submodule, and special-file
previews return notices. Non-UTF-8 filenames return `InvalidOutput` rather than
silently changing the path. Symlink files show their link text, and parent
symlinks cannot escape the repository.

Layout uses an LCS alignment with a four-million-cell budget; expensive edit
regions become full replacements with `simplified = true`, preserving all text.
Highlighting falls back to plain spans after a 4 KiB line or its cooperative
budget. Patch fallbacks provide layout and search; full-document highlighting
is only available for previews with old/new text. List/history operations have
15-second deadlines and file reads have 10-second deadlines. Dropping an async
Git request kills its active child. Spawned CPU workers finish their bounded
work even if their waiting future is dropped.
