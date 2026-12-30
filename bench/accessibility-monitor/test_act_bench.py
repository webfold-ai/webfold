import unittest
from act_bench import evaluate, verdict, select

def report(state="passed"):
    return {"webfoldAccessibility":{"schema":"webfold-accessibility-v1","state":"complete","expectedRules":105,
        "rules":[{"id":"button-name","state":state}]+[{"id":str(i),"state":"inapplicable"} for i in range(104)]}}

def row(i, state="passed", approved=True, rule="97a4e1"):
    return {"ruleId":rule,"testcaseId":str(i),"url":str(i),"expected":state,"approved":approved}

class Tests(unittest.TestCase):
    def test_unknown_and_missing_are_not_pass(self):
        self.assertEqual(verdict({},["button-name"]),"not_measured")
        self.assertEqual(verdict(report("incomplete"),["button-name"]),"incomplete")
        self.assertEqual(verdict(report(),["unknown"]),"not_measured")
        broken=report();broken["webfoldAccessibility"]["rules"].pop()
        self.assertEqual(verdict(broken,["button-name"]),"not_measured")
    def test_denominators_observed_disagreement(self):
        rs=evaluate([row(1),row(2,"failed"),row(3)],lambda url:(report(),None) if url!="3" else (None,"timeout"),10)
        self.assertEqual((rs["selected"],rs["decided"],rs["matched"],rs["disagreed"]),(3,2,1,1))
        self.assertEqual(rs["agreement_all_selected"],1/3)
    def test_inventory_unknown(self):
        rs=evaluate([row(1)],lambda _: (None,"not_measured"),1)
        self.assertIsNone(rs["agreement_among_decided"])
        self.assertEqual(rs["matched"],0)
    def test_stratify_and_approved_only(self):
        s=select([row(1),row(2),row(3,"failed"),row(4,approved=False),row(5,rule="unknown")],2)
        self.assertEqual({x["expected"] for x in s},{"passed","failed"})
        self.assertEqual(len(s),2)

if __name__=="__main__": unittest.main()
