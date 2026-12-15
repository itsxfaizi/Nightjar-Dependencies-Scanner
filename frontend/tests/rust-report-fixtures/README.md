# Rust lockfile version fixtures

These inert reports were generated with the unchanged Rust scanner at
`90d2129`, using `parse_lockfile`, `report::assemble`, and `to_json`.
Each npm lockfile was `{"lockfileVersion":<version>,"packages":{}}`.
The mixed case also retained a Cargo v4 lockfile with one registry package,
`review-fixture@1.0.0`. The JSON keeps the original integer literals so browser
tests exercise ordinary HTTP JSON decoding and its precision boundary.
