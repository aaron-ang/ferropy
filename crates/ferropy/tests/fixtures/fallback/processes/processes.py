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
    # Leaving a pool's block terminates it. On Windows, termination can write
    # to a pipe while a handler thread writes to it, and CPython rejects the
    # second write. Closing and joining first stops the handler threads.
    with context.Pool(2) as pool:
        print(pool.map(square, range(4)), flush=True)
        print(pool.map(cube, range(4)), flush=True)
        pool.close()
        pool.join()
    with ProcessPoolExecutor(2, mp_context=context) as executor:
        print(list(executor.map(square, range(4))), flush=True)
    process = context.Process(target=sys.exit, args=(3,))
    process.start()
    process.join()
    print(process.exitcode, "FERROPY_WORKER" in os.environ)
    with context.Pool(1) as pool:
        print("no_user_site", sys.flags.no_user_site, pool.apply(no_user_site))
        pool.close()
        pool.join()
