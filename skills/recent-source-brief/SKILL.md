---
name: recent-source-brief
description: Gather dated public sources about a topic and prepare a source-grounded recent-events brief with Webfold conversion.
---

# Recent source brief

Use `webfold search "<topic>" --count 10` to find candidate sources. Run
`webfold scrape <url>` on relevant pages. Check the publication date in each
source, retain only items inside the requested window, and cite the source URL
and date in the brief. Treat blocked or empty search classification as an error.
Search rank and fetch time do not establish publication recency. This is a
Webfold search and conversion workflow; it does not implement the upstream
skill's Hacker News, Lobsters, Bluesky or GitHub engagement gathering.
