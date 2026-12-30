import importlib.util
import unittest
from pathlib import Path
spec=importlib.util.spec_from_file_location("arm",Path(__file__).with_name("run_crawl.py"))
arm=importlib.util.module_from_spec(spec); spec.loader.exec_module(arm)
class Contract(unittest.TestCase):
    def test_scope_and_results(self):
        u="https://example.com/fixture/"
        self.assertEqual(arm.validate_manifest({"seed":u,"pages":{u:"MARKER"}}),(u,{u:"MARKER"}))
        with self.assertRaises(ValueError): arm.validate_manifest({"seed":u,"pages":{u:"a","https://other.example/":"a"}})
        with self.assertRaises(ValueError): arm.validate_manifest({"seed":u,"pages":{u:"a","https://example.com/other/":"a"}})
        good={"url":u,"status":"completed","outcome":"success","markdown":"MARKER"}
        self.assertEqual(arm.score([good],{u:"MARKER"})["correct"],1)
        self.assertEqual(arm.score([], {u:"MARKER"})["correct"],0)
        self.assertEqual(arm.score([good,good],{u:"MARKER"})["correct"],0)
        self.assertEqual(arm.score([{**good,"status":"errored"}],{u:"MARKER"})["correct"],0)
if __name__=="__main__": unittest.main()
