# AU-L0 portal registry (verified 2026-10-10)

Each entry below was probed live (HEAD/GET, with follow redirects) and the response
recorded in `portal_probe.tsv`. Where the platform is CKAN, the API endpoint, CKAN
version, package count, and licence convention are recorded.

| Jurisdiction | Portal URL | Platform | CKAN version | Endpoint path | Licence field | Package count | Status |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Jurisdiction | Portal URL | Platform | CKAN version | Endpoint path | Licence field | Package count | Status |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Federal (data.gov.au) | https://data.gov.au | CKAN | 2.11.6 | /data/api/3/action/ | license_id (cc-by) | 141313 | verified |
| NSW DPE | https://data.nsw.gov.au | CKAN | 2.11.5 | /data/api/3/action/ | license_id (lsba, cc-by, ...) | 4070 | verified |
| NSW Open | https://open.nsw.gov.au | CKAN | 2.11.5 | /data/api/3/action/ | (self-signed cert) | None | verified via -k |
| VIC discover | https://discover.data.vic.gov.au | CKAN | (status_show 400) | /api/3/action/ | license_id (cc-by) + custom_licence_text | 4415 | verified |
| VIC landing | https://www.data.vic.gov.au | Drupal (not CKAN) | - | - | - | None | verified (no API) |
| QLD | https://www.data.qld.gov.au | CKAN | (hidden) | /api/3/action/ | license_id (CC-BY-4.0) | 19019 | verified (ckan_version suppressed) |
| SA | https://data.sa.gov.au | CKAN | 2.9.12 | /data/api/3/action/ | license_id (cc-by) + rights_statement | 771 | verified |
| WA catalogue | https://catalogue.data.wa.gov.au | CKAN | 2.11.5 | /api/3/action/ | license_id (cc-by) | 2916 | verified |
| WA front | https://data.wa.gov.au | Drupal (front only) | - | - | - | None | verified (CKAN at catalogue.*) |
| TAS LISTdata | https://listdata.thelist.tas.gov.au | Apache directory listing | - | - | - | None | verified (not CKAN) |
| TAS data.thelist | https://data.thelist.tas.gov.au | Custom SIF portal | - | - | - | None | verified (not CKAN) |
| ACT | https://www.data.act.gov.au | Socrata (data.json + /api/catalog/v1) | - | /data.json | license (string) + accessLevel | 483 | verified (Socrata, not CKAN) |
| NT | https://data.nt.gov.au | CKAN | 2.11.6 | /api/3/action/ | license_id (cc-by) | 795 | verified |

## Verdict by jurisdiction (CKAN runner?)

| CKAN runners | Non-CKAN portals |
| --- | --- |
| data.gov.au (federal) | data.act.gov.au (Socrata) |
| data.nsw.gov.au | listdata.thelist.tas.gov.au (flat Apache directory) |
| open.nsw.gov.au | www.data.vic.gov.au (Drupal landing) |
| discover.data.vic.gov.au | data.wa.gov.au (Drupal front; CKAN at catalogue.*) |
| www.data.qld.gov.au | data.thelist.tas.gov.au (custom SIF) |
| data.sa.gov.au | |
| catalogue.data.wa.gov.au | |
| data.nt.gov.au | |
