
import sys
from functools import partial
from importlib import _bootstrap
from importlib.machinery import PathFinder


class Loader:
    def __init__(self, source, run):
        self.source = source
        # A builtin adds no frame, so importlib removes its own frames from
        # the traceback of a top level that raised, as it does for source.
        self.exec_module = partial(_bootstrap._call_with_frames_removed, run, source)

    # The source's loader answers everything else, such as get_source. Legacy
    # callers of load_module or get_code, such as runpy, run the source.
    def __getattr__(self, name):
        if name == 'source':
            raise AttributeError(name)
        return getattr(self.source, name)


class Finder:
    def __init__(self, modules):
        self.modules = modules

    def find_spec(self, name, path=None, target=None):
        run = self.modules.get(name)
        if run is None:
            return None
        spec = PathFinder.find_spec(name, path, target)
        if spec is not None and spec.loader is not None:
            spec.loader = Loader(spec.loader, run)
        return spec


sys.meta_path.insert(sys.meta_path.index(PathFinder), Finder(modules))
