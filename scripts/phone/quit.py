import glob, os, plistlib, signal, sys

device = sys.argv[1]


def end(name):
    for pid in filter(str.isdigit, os.listdir("/proc")):
        try:
            env = open(f"/proc/{pid}/environ", "rb").read()
            program = open(f"/proc/{pid}/cmdline", "rb").read().split(b"\0")[0].decode()
        except OSError:
            continue
        if program.startswith("/Volumes/SystemRoot/") and program.endswith(name) and device.encode() in env:
            os.kill(int(pid), signal.SIGKILL)


end("/Expo Go")
# Expo Go's welcome sheet and floating button sit over every screen until it has been told.
for path in glob.glob(f"{device}/data/Containers/Data/Application/*/Library/Preferences/host.exp.Exponent.plist"):
    with open(path, "rb") as f:
        prefs = plistlib.load(f)
    prefs |= {
        "EXDevMenuIsOnboardingFinished": True,
        "EXDevMenuShowFloatingActionButton": False,
        "ExpoGoOnboardingFinished": True,
    }
    with open(path, "wb") as f:
        plistlib.dump(prefs, f)
end("/cfprefsd")
