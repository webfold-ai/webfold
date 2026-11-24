import unittest
from helpers import aise_ids, webfold_ids, metrics

class Helpers(unittest.TestCase):
    def test_provider_id_normalized(self):
        self.assertEqual(aise_ids([{'id':'claude:abc','provider_session_id':'abc'}]), ['abc'])
        self.assertEqual(aise_ids([{'id':'claude:abc'}]), ['abc'])

    def test_webfold_passages_deduplicated(self):
        self.assertEqual(webfold_ids('/corpus/abc.jsonl:1\ttext\n/corpus/abc.jsonl:2\tother\n'), ['abc'])

    def test_empty_hits_are_misses(self):
        self.assertEqual(metrics([], ['abc']), {'hit1':0,'hit5':0,'rr':0})

    def test_rank_two(self):
        self.assertEqual(metrics(['def','abc'], ['abc']), {'hit1':0,'hit5':1,'rr':0.5})

    def test_positive_and_irrelevant(self):
        self.assertEqual(metrics(['abc'], ['abc'])['hit1'], 1)
        self.assertEqual(metrics(['def'], ['abc'])['rr'], 0)

if __name__ == '__main__': unittest.main()
