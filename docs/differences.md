# Known differences from CPython

Native code matches what the Python documentation guarantees. A fallback
binary runs its program in an embedded CPython, so most behavior matches
`python app.py`. This page lists the known differences of each.

## Native error messages

Except as this page lists, native code raises the exception type CPython
raises, at the same point, on every supported release. Its messages keep the
details that identify the failure, such as a missing key or an argument's
name, but use one wording for every release. They do not suggest similar
names, and an import error does not name the module's file or suggest a
circular import.

## Dicts and sets changed during iteration

Native code raises `RuntimeError` at the next step of a loop over a dict, one
of its views or a set, after the loop adds or removes a key or element. It
raises even when the container ends up the same size, and even when the loop
was at its last entry, and uses one message for each kind of container.
CPython may instead finish the loop or visit the new key. Replacing the value
of an existing key is allowed, as is an operation that leaves a set's
elements as they were, such as adding one it already holds. A loop that ends
before its next step raises nothing. Searching `d.values()` with `in` follows
the same rules when an `__eq__` changes the dict.

When the `__repr__` of an object in a dict removes keys while the dict is
converted to text, that text can leave out keys that the dict still holds.

## When `__del__` runs

Native code runs `__del__` when the last reference to an object goes away. It
can drop a local variable's reference after the variable's last use, and an
iterator once it ends, before CPython would. It can keep a value that an
expression only passes along until the end of the statement, after CPython
would. Objects that refer to each other in a cycle are never freed, and objects
that global variables still hold when the program ends do not run `__del__`. An
exception does not keep alive the one that was being handled when it was
raised, except as its `__cause__`.

## Comparing keys that have the same hash

A dict or set compares a key with the stored keys that have the same hash.
Python does not specify their order, so a different number of `__eq__` calls
can run than in CPython. If an `__eq__` changes the dict or set, the lookup
starts again.

If an `__eq__` or `__del__` adds keys to a dict that `{**d}` is copying, or
removes them, native code always raises `RuntimeError`. CPython misses some
changes, and which ones depends on the release. Set methods that read a dict
do not raise the error when an `__eq__` changes it, where CPython can.

## Comparing deeply nested containers

Once a comparison has called an `__eq__`, it raises `RecursionError` when it
reaches containers nested 10,000 deep. The limit in CPython depends on the
release, and is lower in 3.11 and higher from 3.14. Without an `__eq__`, native
code has no limit and raises the error only for a comparison that never ends.

## Sorting objects

Python does not specify which `__lt__` calls `sorted`, `min` and `max` make,
or in what order. Native code can make a different number of them than
CPython, and an inconsistent `__lt__` can leave the values in another order.
Sorting never loses or repeats a value.

## Starred unpacking of an object

For `a, *rest = x`, Python does not specify how often it calls `__iter__`.
CPython calls the `__iter__` of the iterator once more before it collects the
rest. Native code collects every item in one pass.

## Truth of a nested `and` or `or`

In `(a and b) or c`, native code tests an object that `a and b` gives again for
the `or`, as the language reference describes. CPython 3.12 and 3.13 do the
same, but other releases can skip the second test. The result differs only when
`__bool__` has side effects.

## Lengths that `list`, `tuple` and `bytes` ask for

CPython calls the `__len__` or `__length_hint__` of an object that `list`,
`tuple` or `bytes` reads, to reserve space, and raises its error. So does
`math.dist` before Python 3.14. Python does not specify this, and native code
does not call them.

The iterator that `reversed` makes for an object with `__len__` and
`__getitem__` calls `__len__` once, when `reversed` is called. CPython calls it
again when `list` or `tuple` reads that iterator.

## `list.index` before Python 3.14

When `list.index` finds nothing, CPython 3.11 to 3.13 call the `__repr__` of
the value for the text of the `ValueError`. Native code never does, like
CPython from 3.14.

## `issubset` on Python 3.11

On every release, `set.issubset` and `frozenset.issubset` with an iterable
argument stop once they have found every element, as CPython does from 3.12.
So on a 3.11 target, `{1}.issubset([1, []])` returns `True` where CPython
3.11 raises `TypeError`.

## Group sizes in `bytes.hex` before Python 3.15

On every release, native code accepts any `bytes_per_sep` in the range of an
index, as CPython does from 3.15. Earlier releases raise `OverflowError` for
one outside the range of a C `int`.

## Unicode data

Native code follows Unicode 18 on every release. Each CPython release has its
own, older version, from Unicode 14 in 3.11 to Unicode 17 in 3.15. The case and
classification methods of `str`, and `repr`, differ from CPython only for code
points that a version in between added or changed. Most of them are letters that
CPython does not know yet.

A string cannot hold a lone surrogate. Where CPython returns one, as `chr` or a
`str.translate` table can, native code raises `ValueError` instead.

## Exceptions with several built-in base classes

A class that inherits from several built-in exceptions finds `__init__` and
`__str__` as in CPython 3.14 on every release. Until 3.13, every built-in
exception defined its own `__init__`, and `AttributeError` and `NameError` their
own `__str__`. So with `class Exit(ValueError, SystemExit)`, `raise Exit(3)`
exits with status 3 where CPython 3.13 exits with 0. A class of the program
that comes after `ValueError` and before `BaseException` in the method
resolution order runs its own `__init__` too.

## `repr` of an exception group in older Python releases

In CPython 3.11, 3.12 and some early patch releases of later versions, the
`repr` of an exception group shows its current `args`, and writes
`ExceptionGroup(...)` for a group that contains itself. Native code follows
newer releases on every version: it shows the exceptions that the group was
created with. For a group that contains itself through exceptions alone, it
raises `RecursionError` if every group in the cycle shows a list. Otherwise it
writes `(...)` where a tuple of exceptions contains itself.

## Program input in native code

`input()` decodes each line as UTF-8 when it reads it, and raises
`UnicodeDecodeError` for other bytes. CPython decodes larger blocks, and its
encoding and error handling depend on the release and the environment. Native
code has no line editing on a terminal. It reads a standard input that is closed
when the program starts as an empty one, where CPython raises `RuntimeError`.

`sys.argv[0]` is the path that started the binary. When an argument is not valid
Unicode, the first read of `sys.argv` raises `ValueError`, because a string
cannot hold the surrogates that CPython uses.

## The math module in native code

Transcendental functions of `math`, such as `sin`, `exp`, `log`, `erf` and
`gamma`, can differ from CPython's in the last digits, because CPython uses the
platform's C library for them. `lgamma` can differ further near its zeros at 1
and 2, where CPython's result is less accurate.

## Uncaught exceptions in native code

Native code reports an uncaught exception with only the last line of
CPython's traceback, such as `ValueError: text`. For an exception group, it
prints that line and then one line per nested exception, indented two spaces
per level. Native code prints no source lines and no exceptions that the
reported one was raised from. The exit status is the same. It reports an
exception that leaves a generator or coroutine in the same way when the program
drops it before it finishes, which runs its `finally` clauses.

Native code closes a generator, a suspended coroutine or an asynchronous
generator when the last variable or container that holds it goes away: at a
`del`, or when the function returns. A `del` of a parameter has no such effect,
so that generator stays open at least until the call or the generator that has
the parameter ends. Native code may close several generators in another order,
and a function that raises closes its generators before the caller handles the
exception. Generators that module variables hold when the program ends may not
run their `finally` clauses.

When the program drops a coroutine that never ran, native code prints CPython's
warning, such as `RuntimeWarning: coroutine 'work' was never awaited`, to
standard error without the line of the call. The `warnings` module does not
control it.

Native code prints a coroutine, a generator, an asynchronous generator and a
built-in iterator without an address, as `<coroutine object work>`,
`<generator object>`, `<async_generator object items>` and `<zip object>`.

Native code prints the futures of `asyncio` with their class and state alone,
such as `<Task pending>`. For an exception that no code retrieves from a task, or
that a task raises while `asyncio.run` shuts down, it writes CPython's message
and the last line of the traceback to standard error, without the future.
`logging` does not control these messages.

Outside a running event loop, `asyncio.gather` raises `RuntimeError` on every
release unless its first argument is a future, as CPython does from 3.14. Earlier
releases use a default event loop, which is deprecated.

When the program closes a coroutine that awaits the next item of an asynchronous
generator, native code closes the generator too, as CPython does from 3.13.
Earlier releases leave that generator running, so each later use of it raises
`RuntimeError`.

## Values that a generator receives and returns

Native code checks values that Python does not. If the send type of a
generator's annotation leaves out `None`, reading a `yield` that `next` or a
`for` loop resumes raises `TypeError`, because it gives `None`. The type checker
knows no type for the `value` of a `StopIteration`, so native code reads it only
in an assignment to a variable with an annotation, such as
`total: int = stop.value`, or in a class pattern of a subclass, such as
`case Done(value=1)`. The assignment raises `TypeError` if the annotation does
not admit the value, with the limits of
[a call through `Callable[..., R]`](#functions-as-values-in-native-code). In
both, a `float` annotation also admits an `int`, and a `complex` one admits both.
The value of `yield from` over a generator that has already finished, of an
`await` that such a generator answers, or of `athrow` on a finished asynchronous
generator, is `None`, which raises `TypeError` where its annotation leaves out
`None`. An `enumerate`, `zip`, `map` or `filter` over
a generator ends without the value that the generator returns.

A `StopIteration` thrown into a generator whose `yield from` iterates over
anything but a generator is raised there. From Python 3.12, CPython ends the
`yield from` instead.

In a program built without CPython, `except`, `finally` and the `__exit__` or
`__aexit__` of a `with` statement do not run when the stack overflows, when the
allocator runs out of memory, when Ctrl-C interrupts the program, or when
`print` or `input` cannot write its output. The program ends instead. A
sequence repetition whose result does not fit in memory raises `MemoryError`,
which they do handle.
Generators and objects with a `__next__` share the stack when one iterates over
another, so a chain of 20,000 of them can overflow it where CPython has no such
limit. So can the drop of a long chain of suspended generators or coroutines
that each hold the next one.

Recursion has no limit in such a program. A call that recurses deeper than
CPython allows goes on, and a recursion that never ends overflows the stack and
aborts the program. `except RuntimeError`, `except Exception` and broader
clauses, which catch `RecursionError` in CPython, do not run for it. Neither does
a clause that takes its class from a variable, even if `type(error)` gave it
`RecursionError` for a comparison that never ends. Strict mode rejects code that
names `RecursionError`. Without it, such code makes the build include CPython,
whose recursion guards then raise the error in native functions too, although the
depth at which they do can differ.

## Functions and classes as values in native code

Native code prints a function without the address that CPython shows, such as
`<function name>` or `<function outer.<locals>.name>`. It prints a builtin, and
a method of a built-in type, the same way, and every lambda as
`<function <lambda>>`. It prints a method read from an object as
`<bound method Class.name>`, without the object.

A call of a function or a class that a variable or a container holds converts the
arguments to the types that its native code takes. A type checker already proves
them, except through `Callable[..., R]`: there an argument that does not convert
raises `TypeError` at the call, where CPython runs the body until an operation
fails. The conversion does not check the whole annotation: a value outside a
`Literal` or the bound of a type variable, or an item of another type in a
container, passes. It raises `TypeError` where the body reaches code that a type
checker proves unreachable, such as the `else` after a test for each value of
the `Literal`.

A call that makes a built-in exception through a variable of a wider type, such as
`type[Exception]`, raises `NotImplementedError` for the arguments that native code
rejects where it knows the class: several arguments of an `OSError` or a
`SyntaxError`, the keyword arguments of an `AttributeError`, an `ImportError` or a
`NameError`, and the five positional arguments of a `UnicodeDecodeError` or a
`UnicodeEncodeError`. So do two other calls through a variable: `dict` with an
object whose `keys` is not a method, and `type` with three arguments, which
creates a class.

Native code has no cycle collector. It never frees a nested function, a
lambda or a generator that a variable or a container it reads also holds.

## Values of type `Any` in native code

Native code checks a value of type `Any` where it assigns it to a variable with
an annotation, returns it from a function or passes it to a parameter, if the
declared type is not `Any` or `object`. A value that does not convert raises
`TypeError` there, where CPython continues. For example, `count: int = value`
raises it if `value` is `2.5`. As for functions held as values, the conversion
does not check the whole annotation: an item of the wrong type in a `list[int]`
raises `TypeError` when code reads it.

An object of the program's own class can take the place of a generator in the
same way, for example through `setattr`. Calling `send`, `throw` or `close` on it
there raises `NotImplementedError`.

## Attributes that code names as it runs in native code

`setattr` converts the value to the type of an attribute that the class declares
or assigns. A value that does not convert raises `TypeError` at the call, where
CPython stores it. As for functions held as values, the conversion does not check
the whole annotation. An attribute that the class does not declare holds any
value.

`getattr`, `setattr`, `hasattr` and `delattr` raise `NotImplementedError` if the
program computes a name such as `__class__` or `__dict__`, which starts and ends
with two underscores, except that `hasattr` finds one that the class defines. So
does `setattr` if the computed name is that of a method.

## Results of overloaded functions in native code

A call of a function with `@overload` signatures converts the result to the
return type of the signature that a type checker selects. A type checker does
not compare the implementation's results with that signature. A result that
does not convert, such as a `str` for an `int`, raises `TypeError` at the call,
where CPython returns it. As for functions held as values, the conversion does
not check the whole annotation.

## Assertions in native code

Native code always checks `assert` statements, and `__debug__` is `True`. It
ignores `PYTHONOPTIMIZE`, which makes CPython skip them and changes `__debug__`.

## Running the program

The binary runs like `python app.py` from the unpacked directory, except:

- `__file__` names its copy of the entry file, `program/__main__.py`,
  `sys.path[0]` the `program/` directory, and `sys.prefix` the shared
  standard library directory.
- `sys.argv[0]` and `sys.executable` are the binary. Running it with `-c` or
  `-m` starts the program again, except for the processes that
  `multiprocessing` and IDLE start.
- The binary uses its own home, standard library and bundled packages.
  It ignores `PYTHONHOME`, `PYTHONPLATLIBDIR`, `PYTHONPATH` and user
  site-packages. With `PYTHONSAFEPATH=1`, the bundled `program/` directory
  still comes first. The working directory stays off the search path.
- Child processes inherit `FERROPY_WORKER`.

Other interpreter settings, including `PYTHONOPTIMIZE`, `PYTHONWARNINGS`,
`PYTHONDONTWRITEBYTECODE`, `PYTHONUTF8` and `PYTHONINSPECT`, follow CPython.

## Standard library

The standard library leaves out `test`, and a build that imports it fails.

Tcl and Tk, with `tkinter`, `turtle`, `turtledemo` and `idlelib`, come only with
a program that imports one of them, itself or through an installed package. The
build does not see a load through `importlib` or from a compiled extension
module, so name the module with `--include`, as in `--include tkinter`. On
Linux, Tk windows need an X server, as under CPython.

## Installed packages

Ferropy rejects an extension module that an import reaches and that cannot
load in the binary: one for another Python release or platform, one that
defines no function to initialize it, one that calls C API the release
lacks, or one that loads a shared library its package does not ship and not
every system has. It does not check an extension module that only imports
inside functions of installed packages reach, nor one that comes only with
its package, as each fails only if it runs. Ferropy also rejects an import
for which CPython finds bytecode without source, beside the program or among
the installed packages, or a module in a zip archive, even where a later
entry of `sys.path` has the source. The binary does not run the packages'
`.pth` files.

The build does not search user site-packages (`pip install --user`) or
`PYTHONPATH`. It follows `import` statements, `__import__` calls whose name is a
literal or starts with that of a package, as in `f"plugins.{name}"`, and calls
to `pkgutil.iter_modules` and `pkgutil.walk_packages` on the `__path__` of a
package, which add all of the submodules that `pkgutil` lists for the package.
It warns where it cannot tell which package `pkgutil` searches, and where the
program itself passes `__import__` any other name, but not for modules that come
only with a package that has compiled modules. Modules that the program or a
package loads with `importlib.import_module` or entry points from another
distribution are left out without a warning. Name missing modules with
`--include`, once per module, as in `ferropy build --include plugins.loaders
app.py`.

The build also leaves out imports that a constant test rules out. It relies on
`typing.TYPE_CHECKING` being `False` at runtime, as Python documents, and on a
module's own `TYPE_CHECKING = False`. In the program's modules, it also relies
on `sys.platform` and `sys.version_info`, unless the module that tests them
assigns them. The build does not see changes made in other ways, such as
`typing.TYPE_CHECKING = True`, an assignment from another module or a write
through `globals()`. After such a change, the binary may lack the modules that
code under the test imports. Name those modules with `--include` too.

## Native code

Free-threaded targets currently run every function from source. The internal
CPython support crate requires 3.14.11 or 3.15.3 and later to honor
native-loop GC stop requests; earlier patch releases keep running from
source.

Native functions run without a Python frame. A function that calls `locals`,
`eval`, `sys._getframe`, a `logging` method or another standard library
function that reads its caller's frame therefore runs from source, as does one
that calls a value whose type does not say what it runs, such as a `Callable`
parameter. These differences remain:

- Code that a native function calls does not see it on the call stack.
  `warnings.warn` with `stacklevel=2` in a Python helper names the caller of
  the native function, and `namedtuple` records that caller's module. An
  iterator that calls `locals` or `eval` only once something consumes it, such
  as `map(eval, names)` that another function made, reads the frame of the
  native function's caller.
- The traceback of an exception that a native function catches holds variables
  that native code keeps as numbers, booleans or lists of numbers as they were
  when the `except` or `finally` block began. A new value that the block
  assigns to one may show only once the function returns, and an old value
  whose `int` or `float` subclass defines `__del__` drops only as the block
  ends. All variables are missing between the end of the block and the
  return.
- A native function's arguments stay alive until it returns, even if it assigns
  to the parameter earlier.
- If an `except E as name` block in a native function assigns to `name`, the new
  value drops before the exception is released instead of after it.
- `f_lasti` and `f_lineno` of a native function's frame name the last
  operation that raised. They do not follow the function through its `except`
  and `finally` blocks, a bare `raise` or its return.
- A caught exception that outlives the native function that caught it keeps
  that function's frame. Its `f_back` names the nearest caller that had a
  frame when the function returned, which leaves out native callers.
- `f_lasti` and `tb_lasti` always name the instruction itself. For a direct
  call of a Python function, 3.12 names the end of the instruction's inline
  cache instead.
- `clear` on the frame of a native function that is still running empties it
  instead of raising `RuntimeError`.
- `tb_lasti` can name another copy of an operation where CPython compiles it
  twice: the condition of a `while` loop on 3.12 and 3.13, and a comparison
  used as a condition on 3.12.

## Paths of modules in Python extensions

A module in a Python extension runs under its path in the project, such as
`app.py` or `pkg/core.py`, with `/` on every platform. CPython uses the path that
it loaded the source from. Tracebacks, warnings and `co_filename` show the
project path, so it does not equal `__file__`, which names the extension or a
path beside it, and a directory in the `skip_file_prefixes` of `warnings.warn`
does not match it.

Source lines still appear, because the extension puts them in `linecache`. Where
Python reads the file instead, it can find another file of that path in the
working directory: after `linecache.clearcache()`, and when 3.11 and 3.12 print an
uncaught exception.

## Crashes

A fallback binary without native functions runs a host stripped of its
symbol table, so a panic inside the host prints a backtrace without function
names. Python tracebacks are unaffected.
