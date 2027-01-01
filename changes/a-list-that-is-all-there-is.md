### Added

- `sandbox.network.onlyAllowed` lets commands reach only the hosts that you have allowed, and refuses every other one without a question. A company can set `sandbox.network.onlyCompany`, and then only its own hosts count. Claude Code's `strictAllowlist` and `allowManagedDomainsOnly` are read as these two.
