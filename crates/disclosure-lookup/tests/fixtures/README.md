# Recorded lookup.disclose.io responses

Real answers from `POST https://lookup.disclose.io/api/lookup`, recorded on 2026-12-22 at
09:50 UTC with the headers this crate sends (`User-Agent: disclosure-lookup/0.1.0 session=<uuid>`,
`X-Lookup-Client`, `X-Lookup-Session`, `Accept`/`Content-Type: application/json`), five requests
in one anonymous session, then cut to the fields the crate reads:

- kept: `input`, `assetType`, `status`, `attribution` (`confidence`, `organization`,
  `parentCompany`, `jurisdiction`), each contact's `type`, `value`, `confidence`, `source`,
  `label`, `verified`, `entity`, `relation`, `routeClass`, `deliveryAgent`, `purpose`, and
  `routeSummary` (`recommendedContactIndex`, `routeClass`, `headline`, `firstPartyFound`,
  `ownerRouteFound`, `coordinatorAvailable`);
- dropped: everything else (`requestId`, `timestamp`, `hasErrors`, `details`, `dataSources`,
  `chains`, `contactGroups`, `possiblePages`, `notice`, longer labels).

| file | input | status | verified direct routes |
|---|---|---|---|
| `github.com.json` | github.com | complete | 7 (HackerOne program recommended, then related parties) |
| `cloudflare.com.json` | cloudflare.com | complete | 5 (HackerOne program recommended; a first-party page among them) |
| `mozilla.org.json` | mozilla.org | complete | 7 (first-party recommended; `hostmaster@mozilla.org` listed twice upstream) |
| `example.com.json` | example.com | failed | 0 (`routeClass: none`) |
| `unverified-only.json` | thisdomaindoesnotexist-zz9.com | partial | 0 (convention guesses only; CERT/CC as coordinator) |

The API's answers change over time; these files are what the crate was tested against, not a
promise about the domains. No test reads the network: `tests/cli.rs` only runs inputs the
contract says are never sent, and the request path is exercised in `src/run.rs` on these files.
