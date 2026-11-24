"""Workflow definitions shared by the stateful drivers and the scorer (known inventory comes from the fixture's own data)."""
import aspnet_site as A

# W1: unfiltered, default sort: every record, every page.
# W2: jurisdiction index 2 + dependent type + sort Title (twice => descending): expected ids, ORDER and count.
# W3: on the W2 result set, download every attachment on every page and open the detail page of the first 10 records.
W2 = dict(j=2, t=A.types_for(2)[1], sk="Title", sd="desc")


def w2_state():
    return dict(A.blank(), j=W2["j"], t=W2["t"], sk="Title", sd="desc")


def expected(workflow):
    if workflow == "W1":
        return [r["rid"] for r in A.query(A.blank())]
    st = w2_state()
    return [r["rid"] for r in A.query(st)]


def expected_attachments(workflow):
    ids = expected("W2" if workflow in ("W2", "W3") else workflow)
    return [i for i in ids if A.RECS[int(i[4:]) - 1]["att"]]


def expected_details(workflow):
    return expected("W2")[:10] if workflow == "W3" else []
