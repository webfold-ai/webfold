# Supplementary username sites (AU / NZ / TryHackMe) - verification log

Date: 2026-10-22. Verified with `webfold username --self-check` run twice, 60 s apart, plus `webfold username <claimed> --no-control` and a never-used name (`noonewouldeverusethis7zq`) end to end. Only GET status_code checks ended up accepted.

## Accepted (7)

| Site | URL pattern | Check | Claimed | Self-check run 1 / run 2 | Notes |
|---|---|---|---|---|---|
| OzBargain | https://www.ozbargain.com.au/user/{username} | status_code | scotty (site founder, uid 1) | reliable / reliable | Username redirects to /user/<uid> (200); unknown name is 404. Case-insensitive. Some other paths (e.g. /user/0) hit a Cloudflare challenge, so watch for flips. |
| aus.social | https://aus.social/@{username} | status_code | aussocialadmin (instance contact account) | reliable / reliable | Mastodon: 200 profile, 404 missing |
| mastodon.au | https://mastodon.au/@{username} | status_code | xrobau (instance admin) | reliable / reliable | |
| theblower.au | https://theblower.au/@{username} | status_code | geton (instance contact) | reliable / reliable | |
| bne.social | https://bne.social/@{username} | status_code | abznak (public directory listing) | reliable / reliable | |
| melb.social | https://melb.social/@{username} | status_code | hugo (instance contact) | reliable / reliable | very small instance |
| mastodon.nz (NZ) | https://mastodon.nz/@{username} | status_code | thomasbeagle (public directory listing) | reliable / reliable | |

End-to-end: `scotty` -> found on OzBargain and mastodon.au, not_found elsewhere; `hugo` -> found on OzBargain, aus.social, melb.social; never-used name -> 7 not_found, 0 unknown. Found means a page exists, not that it is the same person.

## Rejected / not usable

| Candidate | URL pattern tried | Outcome | Reason |
|---|---|---|---|
| TryHackMe | https://tryhackme.com/p/{username} | rejected | Vercel Security Checkpoint (JS challenge): every dynamic path, including /api/*, returns HTTP 429 plus `x-vercel-mitigated: challenge` to curl and to webfold (`unknown: rate limited`). The existing Maigret entry cannot work without running JS; not bypassed. Only the homepage returns 200. |
| Whirlpool | forums.whirlpool.net.au/user/{id} | rejected | Cloudflare JS challenge (403 "Just a moment") |
| HotCopper | hotcopper.com.au/users/{username} | rejected | Cloudflare JS challenge |
| Overclockers AU | forums.overclockers.com.au/members/{username} | rejected | 503 "Temporarily Unavailable" for every path |
| AusGamers | ausgamers.com/members/{username} | rejected | 200 "down for maintenance" page for everything |
| Airtasker | airtasker.com/users/{username} | rejected | Profile slugs are name-initial-numeric-id (e.g. aimee-w-6687974), not usernames; unknown slug returns 200 SPA shell |
| Pozible | pozible.com/profile/{username} | rejected | Pure client-side SPA; identical 200 HTML for any name |
| ProductReview.com.au | productreview.com.au/reviews-by/{x} | rejected | No public username-addressable profile pages found (reviewers shown as display name only); the guessed URL is a 404 for everyone |
| Beyond Blue forums | forums.beyondblue.org.au/... | rejected | 403 (bot protection); forum host later unreachable |
| Geekzone (NZ) | geekzone.co.nz/{username} | rejected | Cloudflare challenge (cf-mitigated: challenge, 403) |
| Trade Me (NZ) | trademe.co.nz member pages | rejected | 406 to non-browser clients; member pages need JS/login |
| Neighbourly (NZ) | neighbourly.co.nz/profile/{x} | rejected | 406, login-gated |
| Gumtree AU | gumtree.com.au | rejected | 403 bot protection, no username URLs |
| Seek | seek.com.au | rejected | 403, no public user profiles |
| data.gov.au (CKAN) | data.gov.au/data/user/{username} | rejected | 403 for all user pages (CKAN restricts user pages; user_list API also 403) |
| Aussie Broadband / Optus / Telstra / Superloop community | various | rejected | Hosts guessed did not resolve through the proxy (502) or redirected to marketing pages; TPG community 403; no verifiable username URLs found |
| Aussie Stock Forums | /members/{username} | rejected | XenForo requires `name.id` in the path; bare username 404s even for real users |
| EEVblog forum (AU) | forum/profile/?user={x} | rejected | SMF login wall ("Login" page for all) |
| inaturalist.ala.org.au | /people/{username} | rejected | Cloudflare challenge |
| aussie.zone (Lemmy) | - | rejected | Cloudflare challenge |
| ATO community, Canva, Kiwibank | - | rejected | 403 / Access Denied |
| kiwiforum.nz | /members/{x} | rejected | 404 on member index; no discoverable username URL scheme |
| Hipages, ServiceSeeking | - | rejected | Business listings, not usernames |
| toot.kiwi (NZ Mastodon) | /@{username} | not pursued | Same Mastodon pattern but only ~13 users; skipped as low value |
| pixelfed.au | /{username} | not pursued | Could not find a real public username to verify |

Counts: 7 accepted; 25 rejected or not pursued (rows above; TryHackMe included).
