"""`phone.sh` on a machine made up here: a home, a phone and a service manager that are files and stand-ins. Nothing
of a real simulator or of the person's services is reached."""

import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
# Each is asked as phone.sh asks the real one. A service is a file in units/; `frozen` says the phone stands still.
SYSTEMCTL = r"""#!/bin/bash
shift; what=$1; name=${@: -1}; unit="$AT/units/${name%.service}"
case "$what" in
  is-active) [ -e "$unit" ] ;;
  stop) echo "stop $name" >>"$AT/did"; rm -f "$unit" ;;
  show) case "$*" in *LoadState*) [ -e "$unit" ] && echo loaded || echo not-found ;; *MainPID*) echo 71 ;; *ActiveEnter*) cat "$AT/since" ;; *) echo "$AT/sim --phone" ;; esac ;;
esac
"""
SYSTEMD_RUN = r"""#!/bin/bash
while [ "$1" != --unit ]; do shift; done
echo "start $2" >>"$AT/did"; touch "$AT/units/$2"
case "$2" in *-sim) rm -f "$AT/frozen" ;; *-computer) exit 1 ;; esac
"""
SIM = r"""#!/bin/bash
[ "$3" = snapshot ] || exit 0
[ ! -e "$AT/frozen" ] && [ -e "$AT/units/murdock-phone-made-up-sim" ] || exit 1
[ ! -e "$AT/booted" ] || [ "$(date +%s)" -ge "$(cat "$AT/booted")" ] || exit 1
rm -f "$AT/home/phones/made-up/open"  # what the opener on a phone that works does
printf 'app host.exp.Exponent:\n@e1 button "Review" (1,2)\n'
"""


class Phone(unittest.TestCase):
    def setUp(self):
        self.at = Path(self.enterContext(tempfile.TemporaryDirectory()))
        for name in ("bin", "units", "data/var/device-a64-made-up", "home/phones/made-up", "instance"):
            (self.at / name).mkdir(parents=True)
        for name, text in [("bin/systemctl", SYSTEMCTL), ("bin/systemd-run", SYSTEMD_RUN), ("sim", SIM), ("home/opener", "")]:
            (self.at / name).write_text(text)
            (self.at / name).chmod(0o755)
        # Newer than its source, so nothing is compiled.
        os.utime(self.at / "home/opener", (time.time() + 60,) * 2)
        (self.at / "home/phones/made-up/ports").write_text("7470 8090\n")
        (self.at / "units/murdock-phone-made-up-sim").touch()
        (self.at / "since").write_text(f"@{int(time.time()) - 600}\n")

    def phone(self, *args):
        env = os.environ | {
            "AT": str(self.at),
            "PATH": f"{self.at / 'bin'}:{os.environ['PATH']}",
            "HOME": str(self.at / "instance"),
            "MURDOCK_PHONE": "made-up",
            "MURDOCK_PHONE_DIR": str(self.at / "home"),
            "MURDOCK_PHONE_WAIT": "1",
            "X86SIM": str(self.at / "sim"),
            "X86SIM_ROOT": str(self.at / "data"),
        }
        ran = subprocess.run([REPO / "scripts/phone.sh", *args], env=env, capture_output=True, text=True, timeout=60)
        did = self.at / "did"
        return ran, did.read_text().split("\n") if did.exists() else []

    def test_a_phone_that_stands_still_is_booted_again(self):
        (self.at / "frozen").touch()
        ran, did = self.phone("restart")
        self.assertEqual((ran.returncode, ran.stdout), (0, 'app host.exp.Exponent:\nbutton "Review"\n'), ran.stderr)
        self.assertIn("booted again", ran.stderr)
        self.assertIn("stop x86sim-71.scope", did, "what ran on it goes too")
        self.assertLess(did.index("stop murdock-phone-made-up-sim"), did.index("start murdock-phone-made-up-sim"))

    def test_a_phone_that_answers_is_left_running(self):
        ran, did = self.phone("restart")
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual([line for line in did if line.endswith("-sim")], [])

    def test_a_phone_still_on_its_first_boot_is_waited_for(self):
        (self.at / "since").write_text(f"@{int(time.time())}\n")
        (self.at / "booted").write_text(str(int(time.time()) + 4))
        ran, did = self.phone("restart")
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual([line for line in did if line.endswith("-sim")], [])

    def test_the_phone_of_a_checkout_that_is_gone_leaves_nothing_running(self):
        (self.at / "home/phones/gone").mkdir()
        (self.at / "home/phones/gone/checkout").write_text(str(self.at / "no-checkout"))
        ran, did = self.phone("up")  # it ends at the sandbox computer, which no stand-in plays
        self.assertIn("gone: its checkout is gone", ran.stderr)
        self.assertEqual(
            did[:5],
            [f"stop murdock-phone-gone-{it}" for it in ("bundler", "computer", "opener", "sim")] + ["stop x86sim-71.scope"],
        )
        self.assertFalse((self.at / "home/phones/gone").exists())


if __name__ == "__main__":
    unittest.main()
