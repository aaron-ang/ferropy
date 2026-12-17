import threading
from concurrent.futures import ThreadPoolExecutor

lock = threading.Lock()
items = []
counts = {}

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
    print(list(executor.map(lambda x: x * x, range(10))))
print(threading.active_count(), threading.current_thread().name)
