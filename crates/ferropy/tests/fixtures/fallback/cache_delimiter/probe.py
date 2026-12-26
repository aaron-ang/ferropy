import importlib.resources
import abc
import codecs
import io
import multiprocessing
import os
import sqlite3
import sys
import sysconfig
from concurrent.futures import ProcessPoolExecutor


def probe(prefix, executable, base_executable):
    import helper

    resource = importlib.resources.files('email').joinpath('message.py')
    database = sqlite3.connect(':memory:')
    result = database.execute('select 42').fetchone()[0]
    database.close()
    return (
        sys.prefix == sys.base_prefix == sys.exec_prefix == sys.base_exec_prefix == prefix,
        sys.executable == executable and sys._base_executable == base_executable,
        os.path.isfile(sys.executable),
        os.path.isfile(sys.argv[0]),
        resource.is_file(),
        sys.platform == 'win32' or os.path.isfile(os.__file__),
        all(os.path.isfile(module.__file__) for module in (abc, io, codecs)),
        sysconfig.get_path('purelib').startswith(sys.prefix),
        os.environ.get('PYTHONHOME') == (sys.argv[2] if sys.argv[2] != 'unset' else None),
        result,
        helper.VALUE,
        sys.flags.optimize,
        sys.flags.safe_path,
        sys.flags.dev_mode,
        sys.flags.no_site,
        sys.flags.ignore_environment,
        sys.flags.isolated,
        'site' in sys.modules,
        sys.warnoptions,
        sorted(sys._xoptions.items()),
    )


if __name__ == '__main__':
    print(probe(sys.prefix, sys.executable, sys._base_executable))
    print(sys.argv[1], len(sys.argv))
    context = multiprocessing.get_context(sys.argv[1])
    with ProcessPoolExecutor(1, mp_context=context) as pool:
        print(pool.submit(probe, sys.prefix, sys.executable, sys._base_executable).result())
