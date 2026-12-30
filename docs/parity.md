# Sandbox parity

| Requirement | Test |
|---|---|
| Clean environment drops credential names | `clean_environment_drops_credential_names` |
| Clean environment keeps build variables | `clean_environment_keeps_build_environment` |
| Bounded, lossless command output | `output_queue_is_bounded_and_lossless` |
| Shell exit does not wait for background pipe holders | `wait_does_not_follow_a_background_pipe_holder` |
| Process groups stop all descendants | `stop_terminates_the_process_group` |
| Domain deny overrides an allowed parent | `network_policy_matches_domain_boundaries` |
| Unix socket is refused with an unconfined working twin | `sandbox_unix_socket_boundary_has_a_working_twin` |
| Capability detection fails closed | `capability_detection_is_fail_closed` |
| NUL command is rejected before spawn | `nul_command_is_rejected` |
| Process group stop and bounded drain | `stop_terminates_the_process_group` |
| One-gigabyte-style output is lossless through a bounded queue | `output_queue_is_bounded_and_lossless` |
| Linux/macOS confinement fails closed or blocks escape attempts | `sandbox_refuses_or_blocks_escape_attempts` |
| Private IPv4, IPv6 and mapped addresses are denied | `private_address_forms_are_denied` |
| Domain suffix matching does not accept lookalikes | `network_policy_matches_domain_boundaries` |
| Local proxy rejects loopback CONNECT and is cancelled with its command | `proxy_rejects_private_connect_targets` |
| Background descendants cannot keep output wait open | `wait_does_not_follow_a_background_pipe_holder` |

The macOS-only Seatbelt execution path runs in macOS CI. Linux escape coverage runs in Linux CI.
The Rig E2B box runs as `tester` and records a refusal when its outer seccomp policy blocks a
nested bubblewrap filter. The test-only container override is never compiled into release code.

Rows still requiring platform-specific harness work are SAFE-004, SAFE-005, SAFE-008's interactive
program branch, SAFE-009, SAFE-010, SAFE-011, SAFE-012, SAFE-013, SAFE-014, SAFE-015, SAFE-017 through
SAFE-040, SAFE-041 through SAFE-146, SAFE-148, SAFE-149, SAFE-152, SAFE-163 through SAFE-170, and
STATE-150 through STATE-166. Windows job objects and restricted tokens remain deliberately refused
by `can_confine` until their boundary is implemented.
