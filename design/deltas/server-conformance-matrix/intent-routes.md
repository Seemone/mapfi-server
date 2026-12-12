# Intent Route Map: server-conformance-matrix

One table per intent item. `must` is the one-line condition the design has to meet on that route; it is not a test case. Facts are cited by reference.

## O1
| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O1.1 | payload golden vectors from `./INTERFACE.md` §15.1 (first bytes and full-body hash for every listed N; the sub-`min_bytes` row at generator level) | INTERFACE §15.1 | each vector is asserted — the rows at or above `min_bytes` against the binary's download body, the 16-byte row at generator level — never against a reimplementation | RQ-SRV-020 | T-golden-payload |
| O1.2 | canonical hello and error JSON from `./INTERFACE.md` §15.2 (field order, sorted capabilities, error envelope) | INTERFACE §15.2 | parsed JSON and exact bytes where stated match the frozen golden | RQ-SRV-020 | T-golden-json |
| O1.3 | the same fixtures executed on every target in [[F-SCM-tier1-targets]] | intent O1 | endianness/overflow differences on one target fail the matrix rather than being waived | RQ-SRV-021 | T-ci-tier1 |

## O2
| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O2.1 | byte parsing: clamp, reject, duplicate and malformed `bytes` values (T-04…T-10) | INTERFACE §15.3 | status, `Content-Length` and body/hash follow §4.3 and §15.1 | RQ-SRV-020 | T-bytes |
| O2.2 | status and header cases: 404, 405, 426, 503 and version handling (T-02, T-11…T-13) | INTERFACE §5 | status codes, `Allow` and error envelope match §5; the cap is [[F-SCM-download-cap]] | RQ-SRV-020 | T-status |
| O2.3 | discovery and lifecycle: goodbye, degraded mode, TXT/SRV/A/AAAA (T-14, T-15, server half of T-16) | INTERFACE §2.7, §10 P-9 | degraded selftest state and record order are asserted without changing the responder | RQ-SRV-020 | T-discovery-cases |
| O2.4 | limits and warm-up: hello limits fields, warm-up then measured download, four concurrent streams (T-19, T-20, server half of T-24) | INTERFACE §6.2, §15.3 | fields and sequential/concurrent request outcomes are asserted as server behaviour | RQ-SRV-020 | T-warmup-streams |
| O2.5 | hello with header and repeated ping on one connection (T-01, T-03) | INTERFACE §4.1, §4.2, §15.3 | the header is echoed, `server_id` equals the TXT `id`, and three pings each return `ok: true` with non-decreasing `server_time_ms` | RQ-SRV-020 | T-hello-ping |

## O3
| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O3.1 | config directory after a full run | INTERFACE §11, §10 P-7 | no measurement or client data under [[F-SCM-no-client-data]] is written there | RQ-SRV-022 | T-no-data-config |
| O3.2 | stdout and stderr during the full run (the binary writes no log file) | INTERFACE §5 message rules | no measurement or client data under [[F-SCM-no-client-data]] is logged | RQ-SRV-022 | T-no-data-logs |
| O3.3 | working directory and other disk artefacts | intent O3 | no new files beyond the stable server id appear under [[F-SCM-no-client-data]] | RQ-SRV-022 | T-no-data-disk |

## O4
| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O4.1 | Tier-1 build plus smoke on [[F-SCM-tier1-targets]] | INTERFACE §10 verification matrix | one unmodified tree builds and passes smoke and all-ok on each target | RQ-SRV-021 | T-ci-tier1 |
| O4.2 | Tier-2 jobs under [[F-SCM-tier2-policy]] | INTERFACE §10 verification matrix | build and unit tests are attempted and never block the matrix | RQ-SRV-021 | T-ci-tier2 |
| O4.3 | restricted-multicast host under [[F-SCM-restricted-host]] | INTERFACE §10 P-9, §2.7 | HTTP stays up and selftest reports degraded; no crash | RQ-SRV-021 | T-ci-restricted-host |

## O5
| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| O5.1 | first-run guide content | INTERFACE §10 P-10 | UDP 5353 and the advertised TCP port are named, per [[F-SCM-windows-first-run]] | RQ-SRV-022 | T-win-doc |
| O5.2 | privilege boundary of the documented allow path | intent O5 | no elevation, admin-only install or privileged step, per [[F-SCM-windows-first-run]] | RQ-SRV-022 | T-win-doc |
| O5.3 | Windows smoke job on [[F-SCM-tier1-targets]] | INTERFACE §10 verification matrix | smoke needs no firewall rule and follows [[F-SCM-windows-first-run]] | RQ-SRV-021 | T-ci-win-smoke |

## D1
| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| D1.1 | one source tree and one binary across targets | intent D1 | no per-OS fork or feature-gated wire relaxation enters the matrix | RQ-SRV-021 | T-ci-tier1 |
| D1.2 | identical golden and wire assertions on each target | INTERFACE §15.4 | no target skips or loosens a golden or contract assertion | RQ-SRV-020 | T-golden-json, T-ci-tier1 |

## D2
| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| D2.1 | best-effort marking of Tier-2 jobs | intent D2 | a Tier-2 failure cannot fail the matrix, under [[F-SCM-tier2-policy]] | RQ-SRV-021 | T-ci-tier2 |

## D3
| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| D3.1 | two upstream surfaces consumed, not stubbed | intent D3, requires RQ-SRV-002/003/004/010/012 | the protocol-core selftest and mDNS degraded state are exercised by the suite | RQ-SRV-020 | T-upstream-wiring |

## C1
| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| C1.1 | version literal on requests, responses and error envelopes | INTERFACE §5, §15.4 | every assertion keeps the contract at [[F-SCM-contract-version]] | RQ-SRV-020 | T-golden-json |
| C1.2 | closed endpoint set | INTERFACE §4, §15.4 | no new endpoint or TXT change makes a case pass; unknown paths stay unknown | RQ-SRV-020 | T-status |

## C2
| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| C2.1 | wiring cases through the real binary and sockets | INTERFACE §15.4 | cases in [[F-SCM-server-case-scope]] that concern wiring never call handlers in-process | RQ-SRV-020 | T-wiring-binary |
| C2.2 | pure logic without sockets | `rust-developer` Testing policy | fixture and payload helpers are unit-tested with no socket or clock | RQ-SRV-020 | T-golden-payload |

## C3
| route id | route | source | must | carried_by | gated_by |
|---|---|---|---|---|---|
| C3.1 | rule gates green | `rust-developer` Gate Commands | dep-sync, lint, format, type-check and both test gates are green | RQ-SRV-021 | T-rust-gates |
| C3.2 | coverage from the same fixture | `rust-developer` Quality Thresholds | coverage uses the conformance fixture, with no separate permissive run | RQ-SRV-021 | T-coverage |
