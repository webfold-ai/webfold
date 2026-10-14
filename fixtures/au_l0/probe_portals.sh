#!/usr/bin/env bash
# Probe each AU open-data portal for CKAN API status_show.
# Records: HTTP status, content-type, response size, and the ckan_version if found.
# Output is appended to portal_probe.tsv with tab-separated columns.

set -u

OUT="${1:-portal_probe.tsv}"
: > "$OUT"

# key<TAB>portal_base<TAB>candidate_paths (space-separated)
PORTALS=(
"data_gov_au	https://data.gov.au	/data/api/3/action/status_show /api/3/action/status_show /data/api/2/action/status_show"
"nsw_dpe	https://data.nsw.gov.au	/data/api/3/action/status_show /api/3/action/status_show"
"nsw_open	https://open.nsw.gov.au	/data/api/3/action/status_show /api/3/action/status_show"
"vic	https://data.vic.gov.au	/data/api/3/action/status_show /api/3/action/status_show"
"vic_open	https://opendata.vic.gov.au	/data/api/3/action/status_show /api/3/action/status_show"
"qld	https://www.data.qld.gov.au	/data/api/3/action/status_show /api/3/action/status_show"
"qld_open	https://open.data.qld.gov.au	/data/api/3/action/status_show /api/3/action/status_show"
"qld_brisbane	https://www.data.brisbane.qld.gov.au	/data/api/3/action/status_show /api/3/action/status_show"
"sa	https://data.sa.gov.au	/data/api/3/action/status_show /api/3/action/status_show"
"wa	https://data.wa.gov.au	/data/api/3/action/status_show /api/3/action/status_show"
"tas_listdata	https://listdata.thelist.tas.gov.au	/opendata/api/3/action/status_show /data/api/3/action/status_show /api/3/action/status_show"
"act	https://www.data.act.gov.au	/data/api/3/action/status_show /api/3/action/status_show"
"nt	https://data.nt.gov.au	/data/api/3/action/status_show /api/3/action/status_show"
)

printf "key\tportal\tpath\thttp_status\tcontent_type\tbytes\tck_version_text\thttp_status_insec\n" | tee -a "$OUT"

for entry in "${PORTALS[@]}"; do
  IFS=$'\t' read -r key base paths <<<"$entry"
  for path in $paths; do
    url="${base}${path}"
    out=$(curl -sS --max-time 12 -o /tmp/probe_body -w "%{http_code}|%{content_type}|%{size_download}" -L "$url" 2>/dev/null || echo "ERR")
    out_insec=$(curl -sS --max-time 12 -k -o /tmp/probe_body_insec -w "%{http_code}|%{content_type}|%{size_download}" -L "$url" 2>/dev/null || echo "ERR")
    http_status=$(echo "$out" | head -c 3)
    body_ct=$(echo "$out" | cut -d'|' -f2)
    body_bytes=$(echo "$out" | cut -d'|' -f3)
    body_ct_insec=$(echo "$out_insec" | cut -d'|' -f2)
    # Look in both bodies for the ckan_version claim
    ver=$(grep -hoE '"ckan_version"[[:space:]]*:[[:space:]]*"[^"]+"' /tmp/probe_body /tmp/probe_body_insec 2>/dev/null | head -1)
    [ -z "$ver" ] && ver="-"
    printf "%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n" "$key" "$base" "$path" "$http_status" "$body_ct" "$body_bytes" "$ver" "$body_ct_insec" | tee -a "$OUT"
    # If we got a real CKAN response, stop for this portal
    if [ -n "$ver" ] && [ "$ver" != "-" ]; then
      break
    fi
  done
done
