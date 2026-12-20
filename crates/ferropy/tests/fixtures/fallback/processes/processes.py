import multiprocessing, os, sys
from concurrent.futures import ProcessPoolExecutor

def square(x):
    environ = "FERROPY_WORKER" in os.environ
    site = "site" in sys.modules, sys.flags.no_site, sys.flags.safe_path
    return x * x, __name__, sys.argv[1:], environ, site

def cube(x: int) -> int:
    return x * x * x

def no_user_site():
    return sys.flags.no_user_site

if __name__ == "__main__":
    method = sys.argv[1]
    context = multiprocessing.get_context(method)
    # A `multiprocessing` pool's result thread and the thread that closes it
    # can write to one pipe at once, which CPython rejects on Windows. The
    # executor locks its writes.
    with ProcessPoolExecutor(2, mp_context=context) as executor:
        print(list(executor.map(square, range(4))), flush=True)
        print(list(executor.map(cube, range(4))), flush=True)
    process = context.Process(target=sys.exit, args=(3,))
    process.start()
    process.join()
    print(process.exitcode, "FERROPY_WORKER" in os.environ)
    with ProcessPoolExecutor(1, mp_context=context) as executor:
        print("no_user_site", sys.flags.no_user_site, executor.submit(no_user_site).result())
