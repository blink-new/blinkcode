### Added

- `--secret-env NAME` lends one command a key that the agent never sees: `read -rs STRIPE_KEY; export STRIPE_KEY; blinkcode -p "list our Stripe plans" --secret-env STRIPE_KEY`. In a CI, where the variable is there already, the last part is enough.
