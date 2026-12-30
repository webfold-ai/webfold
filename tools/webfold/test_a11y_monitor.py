import unittest,tempfile,pathlib,datetime as dt,json,sys
from types import SimpleNamespace
from a11y_monitor import *

IDS={f"rule-{i}" for i in range(105)}
def report(host,device):
    return {"requestedUrl":f"https://{host}/","finalDisplayedUrl":f"https://{host}/",
            "fetchTime":ts(now()),"lighthouseVersion":"13.6.0-webfold","webfoldVersion":"0.2.0",
            "configSettings":{"formFactor":device},"categories":{"accessibility":{"score":0.85}},
            "webfoldAccessibility":{"schema":"webfold-accessibility-v1","state":"complete","catalogue":"axe-core-4.14.0",
              "expectedRules":105,"rules":[{"id":x,"state":"passed","secret":"never export"} for x in IDS]}}

class Tests(unittest.TestCase):
    def test_report(self):
        r=native_projection(report("example.org","mobile"),"example.org","mobile",IDS,now())
        self.assertEqual(r["rule_counts"]["passed"],105)
        self.assertEqual(r["score_bps"],8500)
        self.assertNotIn("secret",json.dumps(r))
    def test_wrong_target_missing_and_duplicate(self):
        for change in ("wrong_host","missing","duplicate","error"):
            r=report("example.org","mobile")
            if change=="wrong_host":r["finalDisplayedUrl"]="https://other.org/"
            elif change=="missing":r["webfoldAccessibility"]["rules"].pop()
            elif change=="duplicate":r["webfoldAccessibility"]["rules"][0]=r["webfoldAccessibility"]["rules"][1]
            else:r["runtimeError"]={"code":"error"}
            with self.assertRaises(ValueError):native_projection(r,"example.org","mobile",IDS,now())
    def test_partial_and_publish_order(self):
        calls=[]
        def run(args,**kw):
            if "desktop" in args:raise subprocess.TimeoutExpired(args,90)
            return SimpleNamespace(returncode=0,stdout=encode(report("example.org","mobile")))
        class R2:
            def put_once(self,key,path):calls.append(("r2",key))
        class DB:
            def persist(self,row):calls.append(("iota",row["run_id"]))
        with tempfile.TemporaryDirectory() as d:
            r,p=receipt(sys.executable,"example.org",IDS,pathlib.Path(d),run)
            self.assertEqual(r["state"],"partial")
            self.assertEqual(r["steps"][1]["state"],"timeout")
            publish(r,p,R2(),DB())
            self.assertEqual([x[0] for x in calls],["r2","iota","r2"])
            self.assertIn("/private/",calls[0][1]);self.assertTrue(calls[-1][1].endswith(".json"))
            (p/"mobile.json").write_text("tampered")
            with self.assertRaises(RuntimeError):publish(r,p,R2(),DB())
    def test_missing_runner_is_unmeasured(self):
        with tempfile.TemporaryDirectory() as d:
            def absent(*a,**k):raise FileNotFoundError()
            r,_=receipt("webfold","example.org",IDS,pathlib.Path(d),absent)
            self.assertEqual(r["state"],"unmeasured")
            self.assertNotIn("score_bps",r["steps"][0])

if __name__=="__main__":unittest.main()
