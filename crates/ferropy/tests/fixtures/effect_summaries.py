import asyncio
import concurrent.futures.process
import concurrent.futures.thread
import inspect
import sys
import threading

primitive = '_start_new_thread' if sys.version_info < (3, 13) else '_start_joinable_thread'
assert primitive in inspect.getsource(threading.Thread.start)
assert 'run_in_executor' in inspect.getsource(asyncio.to_thread)
assert 'run_in_executor' in inspect.getsource(asyncio.BaseEventLoop.getaddrinfo)
assert 'run_in_executor' in inspect.getsource(asyncio.BaseEventLoop.getnameinfo)
assert 'run_in_executor' not in inspect.getsource(asyncio.sleep)
thread_source = inspect.getsource(concurrent.futures.thread.ThreadPoolExecutor._adjust_thread_count)
assert 'Thread(' in thread_source and '.start()' in thread_source
process = concurrent.futures.process
assert issubclass(process._ExecutorManagerThread, threading.Thread)
assert '.start()' in inspect.getsource(process.ProcessPoolExecutor._start_executor_manager_thread)
spawn_source = inspect.getsource(process.ProcessPoolExecutor._spawn_process)
if hasattr(process, '_spawn_worker'):
    assert '_spawn_worker(' in spawn_source
    spawn_source = inspect.getsource(process._spawn_worker)
assert '.start()' in spawn_source
assert '_adjust_thread_count' in inspect.getsource(concurrent.futures.thread.ThreadPoolExecutor.submit)
assert '_start_executor_manager_thread' in inspect.getsource(process.ProcessPoolExecutor.submit)
print('verified')
