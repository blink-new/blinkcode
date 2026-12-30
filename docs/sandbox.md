# Command sandbox

`blinkcode-sandbox` is the `CommandRunner` implementation used by the engine. Every command
gets a cleaned environment, its own process group, and a bounded output queue. The tools crate
keeps the head and tail and writes the complete stream to its size-limited file.

## Host enforcement

- macOS uses `/usr/bin/sandbox-exec` with a generated Seatbelt profile. The profile allows reads
  needed to launch normal tools, writes only to the requested folders and temporary directory,
  and hides SSH, Blink, browser, keychain and Git configuration files. The `docker`, `gpu` and
  `keychain-git` grants are opt-in.
- Linux uses an absolute `bwrap` path with user, PID, UTS, IPC and network namespaces, a read-only
  root, bind-mounted writable folders and a raw seccomp filter that denies tracing, mounts,
  `keyctl`, `io_uring` and namespace changes. Missing bwrap, user namespaces, seccomp, or a
  trusted container environment causes a clear refusal.
- Windows reports `can_confine = false` until the restricted-token and job-object boundary is
  available. Unconfined commands still use a fresh process group.

The `NetworkPolicy` type performs domain-boundary and post-resolution private-address checks for
the local egress proxy. A network-enabled request without a policy is refused. The proxy is
created for that command and its `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` values disappear
when the command ends.

## Output and lifecycle

The public receiver has sixteen 64 KiB slots and receives every byte in order from each stream.
A slow reader applies pipe back-pressure. `wait` returns the shell's exit code without waiting for
a background descendant to close a pipe, while the output reader continues through EOF. Stopping
sends a group signal, waits for the grace period and then sends a force signal. A supervisor always
reaps the direct child. `detach` leaves the process group running for a server that is meant to
outlive the command object.
