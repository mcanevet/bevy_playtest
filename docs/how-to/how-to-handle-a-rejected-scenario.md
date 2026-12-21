# Handle a rejected scenario

Scenario load fails loudly rather than passing vacuously: the takeover
exits 3 and writes a report whose status is `ConfigRejected` (the
in-process `run_scenario` returns `ScenarioError::Rejected`). The complete
rejection list — unsupported knobs (`NotImplemented`: `custom` invariants,
`eventually` mode, target filtering, time windows), invalid values
(negative durations, broken bound pairs, typo'd key names), unknown
fields — is in the [scenario reference](../reference/scenario-schema.md#rejection-at-load).
