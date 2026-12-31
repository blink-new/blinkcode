### Fixed

- On Windows, `blinkcode update` and `blinkcode uninstall` wait up to 10 seconds for a program that has the file open, such as a scanner for viruses. Before, they failed with "used by another process".
