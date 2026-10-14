# Account brief — tolgee/tolgee-js

- surfaces: svelte, angular, react, vue, next · catalogs: 78 · candidate UI strings: 180
- classes: **OTHER_I18N + TOLGEE**
- priority: **37** (fit 22 pain 0 comm 0 act 0 mig 15 reach 0) · confidence: high
- coverage: 0.72 · evidence: 174

- note: no GitHub metadata: commercial/activity scores are 0
- note: reach=0: issue/PR intent analysis not yet implemented

## Evidence

| id | strength | signal | path:line | excerpt |
|---|---|---|---|---|
| ev_0001 | strong | DEP_FINGERPRINT | .github/workflows/publish-examples-check.yml:23 | `'react-i18next',` |
| ev_0002 | strong | DEP_FINGERPRINT | .github/workflows/publish-examples-check.yml:24 | `'vue-i18next',` |
| ev_0003 | strong | DEP_FINGERPRINT | .github/workflows/publish-examples.yml:24 | `'react-i18next',` |
| ev_0004 | strong | DEP_FINGERPRINT | .github/workflows/publish-examples.yml:25 | `'vue-i18next',` |
| ev_0005 | strong | DEP_FINGERPRINT | package.json:25 | `"develop:react-i18next": "npm run develop -- --filter=@tolgee/react-i18next-test` |
| ev_0006 | strong | DEP_FINGERPRINT | package.json:26 | `"develop:vue-i18next": "npm run develop -- --filter=@tolgee/vue-i18next-testapp.` |
| ev_0007 | strong | DEP_FINGERPRINT | packages/i18next/package.json:2 | `"name": "@tolgee/i18next",` |
| ev_0008 | medium | PATH_FINGERPRINT | testapps/next-app-intl/messages/cs.json | `cs.json` |
| ev_0009 | medium | PATH_FINGERPRINT | testapps/next-app-intl/messages/de.json | `de.json` |
| ev_0010 | medium | PATH_FINGERPRINT | testapps/next-app-intl/messages/en.json | `en.json` |
| ev_0011 | medium | PATH_FINGERPRINT | testapps/next-app-intl/messages/fr.json | `fr.json` |
| ev_0012 | strong | DEP_FINGERPRINT | testapps/next-app-intl/package.json:18 | `"next-intl": "3.26.1",` |
| ev_0013 | medium | PATH_FINGERPRINT | testapps/next-app/messages/cs.json | `cs.json` |
| ev_0014 | medium | PATH_FINGERPRINT | testapps/next-app/messages/de.json | `de.json` |
| ev_0015 | medium | PATH_FINGERPRINT | testapps/next-app/messages/en.json | `en.json` |
| ev_0016 | medium | PATH_FINGERPRINT | testapps/next-app/messages/fr.json | `fr.json` |
| ev_0017 | medium | PATH_FINGERPRINT | testapps/next/messages/cs.json | `cs.json` |
| ev_0018 | medium | PATH_FINGERPRINT | testapps/next/messages/de.json | `de.json` |
| ev_0019 | medium | PATH_FINGERPRINT | testapps/next/messages/en.json | `en.json` |
| ev_0020 | medium | PATH_FINGERPRINT | testapps/next/messages/fr.json | `fr.json` |

- do_not_contact: true (default; human review required before any outreach)
