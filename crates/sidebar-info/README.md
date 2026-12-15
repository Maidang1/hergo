# herdr-sidebar-info

Read-only local workspace metadata. Construct `Collector::new(process_info)` in
an active Tokio runtime, pass fresh session snapshots to `update`, and subscribe
to its `watch` channel. `ProcessInfo` is the session adapter for
`pane.process_info`: validate the returned pane id and return the shell PID,
`None` for a pane without a shell, or an error for unavailable ownership.
`update_source` and `collect_once` support callers with their own snapshot types.
This crate does not connect to a server itself or inspect remote host processes.

Every collection has a five-second deadline, with at most four concurrent Git
workspace jobs. Individual commands have two-second deadlines and bounded pipes.
Changing the source cancels the previous generation. `close().await` waits for
the worker; dropping the collector also cancels it. Unchanged sources reuse their
SHA-256 fingerprints, while periodic refreshes still inspect actual Git/process
state. Identical publications retain their `Arc` and do not wake subscribers.

Git inspection preserves unborn branch names and leaves detached/missing branch
names empty. Only the remote host category is published. Port attribution first
uses pane shell descendants, checking process birth and ancestry across two
snapshots to reject PID reuse. Unowned listeners may match a unique canonical
cwd: Git roots include descendants; ordinary shell directories match exactly.
Ambiguous workspaces and symlink escapes are rejected. On hosts without `ps` or
`lsof`, Git metadata remains available and `ports_known` is false. Partial or
timed-out results never claim complete port information.
