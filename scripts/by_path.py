"""For the tests: a script as a module, where its name has a dash or it is in another folder."""

import importlib.util
from pathlib import Path


def load(name):
    path = (Path(__file__).parent / name).resolve()
    spec = importlib.util.spec_from_file_location(path.stem.replace("-", "_"), path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module
