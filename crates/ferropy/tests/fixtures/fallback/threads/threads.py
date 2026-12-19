import threading
from concurrent.futures import ThreadPoolExecutor

lock = threading.Lock()
items = []
counts = {}

def square(x: int) -> int:
    return x * x


def wait(ticks: list[int]) -> bool:
    spins = 0
    while not ticks:
        spins += 1
    return spins >= 0


def work(n):
    for i in range(1000):
        with lock:
            items.append(i)
            counts[n] = counts.get(n, 0) + 1

threads = [threading.Thread(target=work, args=(n,)) for n in range(8)]
for thread in threads:
    thread.start()
for thread in threads:
    thread.join()
print(len(items), sum(items), sorted(counts.items()))
with ThreadPoolExecutor(4) as executor:
    print(list(executor.map(square, range(10))))
ticks: list[int] = []
go = threading.Event()
ticker = threading.Thread(target=lambda: (go.wait(), ticks.append(1)))
ticker.start()
go.set()
print(wait(ticks))
ticker.join()
print(threading.active_count(), threading.current_thread().name)
