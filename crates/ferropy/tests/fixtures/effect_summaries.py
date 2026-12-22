import _thread
import ast
import asyncio
import concurrent.futures._base as executor_base
import concurrent.futures.process as processes
import concurrent.futures.thread as threads
import inspect
import multiprocessing
import multiprocessing.process
import multiprocessing.synchronize
import sys
import textwrap
import threading


def calls(function):
    tree = ast.parse(textwrap.dedent(inspect.getsource(function)))
    return {
        node.func.id if isinstance(node.func, ast.Name) else node.func.attr
        for node in ast.walk(tree)
        if isinstance(node, ast.Call)
        and isinstance(node.func, (ast.Name, ast.Attribute))
    }


def parameter(function, name, position=None):
    parameters = list(inspect.signature(function).parameters)
    assert name in parameters, (function, name)
    if position is not None:
        assert parameters.index(name) == position, (function, name, parameters)


primitive = "_start_new_thread" if sys.version_info < (3, 13) else "_start_joinable_thread"
assert primitive in calls(threading.Thread.start)
assert getattr(threading, primitive) is getattr(_thread, primitive.removeprefix("_"))
parameter(threading.Thread.__init__, "target", 2)
assert primitive not in calls(threading.Thread.__init__)
assert "start" not in calls(threading.Thread.__init__)
assert "_target" in calls(threading.Thread.run)
assert "start" in calls(threads.ThreadPoolExecutor._adjust_thread_count)
assert "_adjust_thread_count" in calls(threads.ThreadPoolExecutor.submit)
assert "submit" in calls(executor_base.Executor.map)
assert not inspect.isgeneratorfunction(executor_base.Executor.map)
assert issubclass(processes._ExecutorManagerThread, threading.Thread)
assert "start" in calls(processes.ProcessPoolExecutor._start_executor_manager_thread)
assert "_start_executor_manager_thread" in calls(processes.ProcessPoolExecutor.submit)
spawn = processes.ProcessPoolExecutor._spawn_process
if hasattr(processes, "_spawn_worker"):
    assert "_spawn_worker" in calls(spawn)
    spawn = processes._spawn_worker
assert "start" in calls(spawn)
assert "_SafeQueue" in calls(processes.ProcessPoolExecutor.__init__)
assert "get_context" in calls(processes.ProcessPoolExecutor.__init__)
assert "register" in calls(multiprocessing.synchronize.SemLock.__init__)
for method in multiprocessing.get_all_start_methods():
    context = multiprocessing.get_context(method)
    assert issubclass(context.Process, multiprocessing.process.BaseProcess)
assert "_Popen" in calls(multiprocessing.process.BaseProcess.start)
assert "_target" in calls(multiprocessing.process.BaseProcess.run)
for executor in (threads.ThreadPoolExecutor, processes.ProcessPoolExecutor):
    parameter(executor.submit, "fn", 1)
    parameter(executor.map, "fn", 1)
    parameter(executor.__init__, "initializer", 3)
assert inspect.iscoroutinefunction(asyncio.to_thread)
assert "run_in_executor" in calls(asyncio.to_thread)
parameter(asyncio.to_thread, "func", 0)
assert inspect.iscoroutinefunction(asyncio.sleep)
assert "run_in_executor" not in calls(asyncio.sleep)
for operation in (asyncio.BaseEventLoop.getaddrinfo, asyncio.BaseEventLoop.getnameinfo):
    assert inspect.iscoroutinefunction(operation)
    assert "run_in_executor" in calls(operation)
assert not inspect.iscoroutinefunction(asyncio.BaseEventLoop.run_in_executor)
assert "submit" in calls(asyncio.BaseEventLoop.run_in_executor)
parameter(asyncio.BaseEventLoop.run_in_executor, "executor", 1)
parameter(asyncio.BaseEventLoop.run_in_executor, "func", 2)
for operation in (sorted, min, max):
    observed = []

    def key(value):
        observed.append(value)
        return value

    operation([2, 1], key=key)
    assert observed == [2, 1]
print("verified")
