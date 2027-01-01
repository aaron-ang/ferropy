# Describe the interpreter: how it finds modules, and the environment markers of
# PEP 508 as `packaging` computes them.
import importlib.machinery
import json
import os
import platform
import sys
import sysconfig

finders = importlib.machinery.BuiltinImporter, importlib.machinery.FrozenImporter


def release(info):
    version = "{0.major}.{0.minor}.{0.micro}".format(info)
    if info.releaselevel != "final":
        version += info.releaselevel[0] + str(info.serial)
    return version


markers = {
    "implementation_name": sys.implementation.name,
    "implementation_version": release(sys.implementation.version),
    "os_name": os.name,
    "platform_machine": platform.machine(),
    "platform_python_implementation": platform.python_implementation(),
    "platform_release": platform.release(),
    "platform_system": platform.system(),
    "platform_version": platform.version(),
    "python_full_version": platform.python_version(),
    "python_version": ".".join(platform.python_version_tuple()[:2]),
    "sys_platform": sys.platform,
}
print(
    json.dumps(
        [
            importlib.machinery.EXTENSION_SUFFIXES,
            [
                name
                for name in sys.stdlib_module_names
                if any(finder.find_spec(name) for finder in finders)
            ],
            sysconfig.get_config_var("Py_GIL_DISABLED") == 1,
            markers,
        ]
    )
)
