# Delta Requirement Checklist: v1 HTTP protocol core, config and selftest

<!-- markdownlint-disable MD013 -->

| Requirement ID | Summary | Tags | Source Section | Round ID | Validating Tests | Operational Guides | Impl Status | Test Status | Notes |
|---|---|---|---|---|---|---|---|---|---|
| RQ-SRV-001 | All configuration lives in one optional-key TOML file at `[[F-SRV-config-path]]`, or at… | `config`, `data-safety`, `portability` | `requirements.md#added` | `ROUND-01` | `T-bind-addr`, `T-cfg-bad-value`, `T-cfg-fields`, `T-cfg-mode`, `T-cfg-no-client-data`, `T-cfg-path`, `T-cfg-precedence`, `T-cfg-stable-id`, `T-cli-surface` | `general -> (no guide yet)` | Done | Passed |  |
| RQ-SRV-002 | `GET /v1/hello` answers `200` with `Content-Type: [[F-SRV-content-type-json]]`, `Cache-Control… | `http`, `api`, `wire` | `requirements.md#added` | `ROUND-01` | `T-hello-content-length`, `T-hello-fields`, `T-ping` | `general -> (no guide yet)` | Done | Passed |  |
| RQ-SRV-003 | `GET /v1/download?bytes=N` parses `N` left-to-right: absent → `[[F-SRV-default-bytes]]`; present… | `http`, `download`, `determinism` | `requirements.md#added` | `ROUND-01` | `T-client-conns`, `T-download-caps`, `T-download-clamp`, `T-download-default`, `T-download-dup`, `T-download-exact`, `T-download-headers`, `T-download-no-logging`, `T-download-reject`, `T-download-reset`, `T-keepalive`, `T-parse-order`, `T-shutdown-signal`, `T-timeouts-config` | `general -> (no guide yet)` | Done | Passed |  |
| RQ-SRV-004 | Every non-2xx response uses the envelope… | `http`, `error-model`, `versioning` | `requirements.md#added` | `ROUND-01` | `T-error-echo`, `T-error-envelope`, `T-error-message`, `T-head`, `T-method-path` | `general -> (no guide yet)` | Done | Passed |  |
| RQ-SRV-005 | `mapfi-server selftest` starts a listener on an OS-assigned ephemeral port (config port `0`; normal… | `cli`, `selftest`, `conformance` | `requirements.md#added` | `ROUND-01` | `T-gates`, `T-selftest-fail`, `T-selftest-json` | `general -> (no guide yet)` | Done | Passed |  |

