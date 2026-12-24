# Synthetic lookup.disclose.io responses

Every response in this directory is **synthetic**: written for this crate to the shapes the
lookup.disclose.io API publishes (its [OpenAPI document](https://lookup.disclose.io/openapi.yaml)
and the published contract), with made-up values. None of them is captured traffic, none is a
copy of a response the upstream project recorded, and none says anything about the domain it
names. They exist so the request path in `src/run.rs` can be tested without the network, and so
the provenance of the fixtures is visible from the repository alone: a reader must not mistake
them for real answers, and an auditor must not have to wonder whose bytes they are. The tests
prove the parser's handling of the shapes, not those bytes.

Each file carries the fields the crate reads, under the API's own names, and leaves out the rest
(`requestId`, `timestamp`, `hasErrors`, `details`, `dataSources`, `chains`, `contactGroups`,
`possiblePages`, `notice`), which the crate never reads:

- kept: `input`, `assetType`, `status`, `attribution` (`confidence`, `organization`,
  `parentCompany`), each contact's `type`, `value`, `confidence`, `source`, `label`, `verified`,
  `entity`, `relation`, `routeClass`, `deliveryAgent`, `purpose`, and `routeSummary`
  (`recommendedContactIndex`, `routeClass`, `headline`, `firstPartyFound`, `ownerRouteFound`,
  `coordinatorAvailable`);
- the vocabulary is the API's: the statuses, the route classes, the contact types and sources,
  the confidence levels and the relations are the values the API uses, so the parser meets the
  same tokens it meets in production;
- the data is invented: the organisations, addresses, URLs, labels and headlines are made up,
  and the domains are placeholders. The URLs and addresses point at `.example` or at a
  placeholder domain. `example.com`, `example.net` and `example.org` are the three names
  RFC 2606 reserves for documentation. `example.edu` and `example.co.uk` are not reserved:
  they are live domains, used here only as placeholders because the crate sends one request
  per registered domain under a listed public suffix, it refuses a name under the reserved
  `.example` top-level domain, and the three reserved names are taken by the other three
  files. They must never be looked up: no test touches the network, and the crate must not be
  run against them.

| file | input | status | verified direct routes |
|---|---|---|---|
| `complete-authorized-agent.json` | example.net | complete | 7 (a managed program recommended, then related parties; a coordinator named apart) |
| `complete-first-party.json` | example.edu | complete | 6 (a first-party policy recommended; `hostmaster@example.edu` and `security@example.edu` each listed twice, kept once) |
| `complete-authorized-agent-and-first-party.json` | example.org | complete | 5 (a managed program recommended, a first-party page among the routes, RDAP and DNS contacts as related parties) |
| `failed-no-route.json` | example.com | failed | 0 (`routeClass: none`, no contacts) |
| `partial-unverified-only.json` | example.co.uk | partial | 0 (convention guesses only; a coordinator named apart) |

Each file keeps the contacts the API would send and the crate drops, in the order the API sends
them: the unverified guesses (`verified: false`, `routeClass: inferred`), the CNA entries and the
coordinator are all present, so the tests prove they are left out of `routes` rather than that
they were never there.

No test reads the network: `tests/cli.rs` only runs inputs the contract says are never sent, and
the request path is exercised in `src/run.rs` on these files.
