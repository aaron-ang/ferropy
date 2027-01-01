
import os
import sys
from functools import partial
from importlib import _bootstrap, _bootstrap_external
from importlib.machinery import ExtensionFileLoader, ModuleSpec, PathFinder, SourceFileLoader
from importlib.util import spec_from_file_location

# Marks the spec of each module that a finder returns, so that every extension
# recognizes a package that another serves.
MARK = 'ferropy bundle'


# A spelling that all paths of one directory share.
def key(path):
    return os.path.normcase(os.path.realpath(path))


class Loader(SourceFileLoader):
    def __init__(self, name, path, source, run):
        super().__init__(name, path)
        self.source = source
        self.exec_module = partial(_bootstrap._call_with_frames_removed, run)

    def get_source(self, name):
        return self.source

    def get_code(self, name):
        return self.source_to_code(self.source, self.path)


class Finder:
    def __init__(self, entry, private, file, directory, modules):
        self.entry = entry
        self.private = private
        self.file = file
        self.directory = directory
        self.modules = modules

    def find_spec(self, name, path=None, target=None):
        found = self.modules.get(name)
        if found is None:
            return None
        # A reload of an extension that another one also bundles stays with it.
        if target is not None and isinstance(getattr(target, '__loader__', None), ExtensionFileLoader):
            return None
        location, kind, run, source = found
        parent = name.rpartition('.')[0]
        # A submodule comes only from its package, which the entry or a bundle
        # started. Otherwise the package's own path decides.
        if parent and not self.owns(parent, path, location, kind):
            return None
        if kind == 'namespace':
            return self.namespace(name, path, location)
        if not parent:
            spec = self.earlier(name)
            if spec is not None:
                return spec
        if kind == 'package':
            spec = spec_from_file_location(
                name, location, loader=Loader(name, location, source, run),
                submodule_search_locations=[os.path.dirname(location)])
        else:
            spec = spec_from_file_location(name, location, loader=Loader(name, location, source, run))
        spec.loader_state = MARK
        return spec

    # The entry and its private namespace stand for the package while the
    # entry initializes, as long as its path holds the submodule. A bundled
    # namespace may already hold portions from elsewhere. A package belongs to a
    # bundle when a bundle serves it, or it is an extension itself, and its
    # directory holds the submodule.
    def owns(self, parent, path, location, kind):
        module = sys.modules.get(parent)
        holder = os.path.dirname(location)
        if kind == 'package':
            holder = os.path.dirname(holder)
        held = path is not None and key(holder) in map(key, path)
        if module is self.entry or module is self.private:
            return held
        spec = getattr(module, '__spec__', None)
        if spec is None:
            return False
        if spec.origin is None:
            namespace = parent in self.modules and self.modules[parent][1] == 'namespace'
            return namespace and (held or not self.abandoned())
        if spec.loader_state != MARK and not isinstance(spec.loader, ExtensionFileLoader):
            return False
        return held

    # Whether the entry failed and its directory is no longer on `sys.path`.
    # Sources elsewhere then win, as they would if the extension were not there.
    def abandoned(self):
        if sys.modules.get(self.entry.__name__) in (self.entry, self.private):
            return False
        return self.position() is None

    def position(self):
        for position, entry in enumerate(sys.path):
            if isinstance(entry, str) and key(entry or os.curdir) == key(self.directory):
                return position
        return None

    # A module beside the extension is shadowed by a source earlier on
    # `sys.path`, as it would be if the extension were not there.
    def earlier(self, name):
        if self.abandoned():
            return PathFinder.find_spec(name)
        position = self.position()
        if position is None:
            return None
        spec = PathFinder.find_spec(name, sys.path[:position])
        return spec if spec is not None and spec.loader is not None else None

    # A regular package anywhere on the search path wins over a namespace,
    # and namespace portions merge as they do for source.
    def namespace(self, name, path, location):
        spec = PathFinder.find_spec(name, path)
        if spec is not None and spec.loader is not None:
            return spec
        locations = list(spec.submodule_search_locations) if spec is not None else []
        if key(location) not in map(key, locations) and not (locations and self.abandoned()):
            locations.append(location)
        # The path follows later changes of its parent's path, as it does for
        # source.
        def find(name, path):
            return self.namespace(name, path, location)

        namespace = ModuleSpec(name, None, is_package=True)
        namespace.submodule_search_locations = _bootstrap_external._NamespacePath(name, locations, find)
        return namespace

    # Binds on the public module each direct submodule that the private
    # namespace still holds under its name.
    def publish(self):
        for name, value in list(vars(self.private).items()):
            if value is not None and sys.modules.get(f'{self.entry.__name__}.{name}') is value:
                setattr(self.entry, name, value)


def install(entry, private, package, modules):
    file = entry.__spec__.origin
    # The paths in the table start at the directory that holds the package. Its
    # own modules lie beside the extension, whatever that directory is called.
    location = os.path.abspath(file)
    # `..` after a symbolic link must stay, because it leaves the link's target.
    if key(location) != key(file):
        location = os.path.join(os.getcwd(), file)
    home = directory = os.path.dirname(location)
    if package is not None:
        directory = os.path.dirname(home)
    table = {}
    for name, rel, kind, run, source in modules:
        base = directory
        if package is not None and name.startswith(package + '.'):
            name = entry.__name__ + name[len(package):]
            base = home
            rel = rel.partition('/')[2]
        # The table separates directories with `/` on every platform.
        table[name] = (os.path.join(base, *rel.split('/')), kind, run, source)
    finder = Finder(entry, private, file, directory, table)
    # A new initialization of the entry replaces the finder of the last one.
    sys.meta_path[:] = [f for f in sys.meta_path if getattr(f, 'file', None) != file]
    sys.meta_path.insert(sys.meta_path.index(PathFinder), finder)
    return finder
