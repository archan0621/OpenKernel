import unittest
from timers import parse


class TimerTrace(unittest.TestCase):
    def test_negative_fixtures(self):
        trace = "SHOT 7 62500000 256\nBACKEND 100\n"
        for cell in [*range(9), 4]:
            trace += f"CHECK {cell} 2 3\n"
            for r in range(2):
                for j, k in [(0,1),(1,1),(2,1),(3,1),(3,2),(3,8),(3,32)]:
                    trace += f"TRACE {cell} {j} {k} {r} 64 100 5 64 1 2 0\n"
            for periodic, n in enumerate((4,2)):
                trace += f"LIVE {cell} {periodic} {n} 100 5 3 {n} 0 10 1 2\n"
                for i in range(n):
                    target = 1+i*10000000
                    trace += f"L {target} {target} {target}\n"
            trace += f"CELL {cell} OK\n"
        trace += "SHOT DONE\n"
        parse(trace, 7)
        for before, after in [("CELL 2 OK", "CELL 2 OKAY"), ("CELL 3 OK", ""),
                              ("L 1 1 1", "L 1 0 0"), ("SHOT DONE", "SHOT DONE\nFAULT"),
                              ("SHOT DONE", "")]:
            with self.assertRaises((ValueError, AssertionError, StopIteration)):
                parse(trace.replace(before, after, 1), 7)
