import dis, json, marshal, sys, sysconfig
sys.set_int_max_str_digits(0)

def positions(instruction):
    p = instruction.positions
    return [p.lineno, p.col_offset, p.end_lineno, p.end_col_offset]

def find(instructions, candidate):
    if candidate[0] == 'at':
        _, span, family, nth = candidate
        found = [i for i in instructions if i.opname in family and positions(i) == span]
        return found[nth] if nth < len(found) else None
    _, first, last = candidate
    found = [
        i for i in instructions
        if i.opname == 'JUMP_BACKWARD' and i.positions.lineno is not None
        and first <= i.positions.lineno <= last
    ]
    return found[-1] if found else None

def encloses(instruction, span):
    p = positions(instruction)
    return None not in p and p[:2] <= span[:2] and p[2:] >= span[2:]

def constant_index(instructions, span, usage):
    if usage is None:
        return None
    exact = [i for i in instructions if positions(i) == span]
    constants = {'LOAD_CONST', 'RETURN_CONST'}
    if usage[0] == 'text':
        found = {
            i.arg for i in instructions if i.opname in constants
            and type(i.argval) is str and i.argval == usage[1] and encloses(i, span)
        }
        return found.pop() if len(found) == 1 else None
    if usage[0] == 'value':
        exact = [i for i in exact if i.opname not in constants or i.argval is not None]
        values = [i for i in exact if i.opname not in {'RETURN_VALUE', 'NOP', 'RESUME', 'EXTENDED_ARG'}]
        return values[-1].arg if values and values[-1].opname in constants else None
    kind = frozenset if usage[0] == 'set' else tuple
    found = [
        i for i in exact if i.opname in constants and type(i.argval) is kind
        and (usage[0] != 'keys' or len(i.argval) == usage[1])
    ]
    return found[0].arg if len(found) == 1 else None

def place(code, sites):
    instructions = list(dis.get_instructions(code))
    placed = []
    for candidates, fallback, usage in sites:
        found = next(filter(None, (find(instructions, c) for c in candidates)), None)
        if found is None:
            enclosing = [i for i in instructions if encloses(i, fallback)]
            if enclosing:
                found = max(enclosing, key=lambda i: (positions(i)[:2], [-x for x in positions(i)[2:]]))
        if usage and usage[0] == 'free':
            index = code.co_freevars.index(usage[1])
        else:
            index = constant_index(instructions, fallback, usage)
        if found is None:
            placed.append([-1, fallback[0], index])
        else:
            placed.append([found.offset, found.positions.lineno, index])
    return placed

def codes(code):
    for const in code.co_consts:
        if isinstance(const, type(code)):
            yield const
            yield from codes(const)

sources, requested, optimize = json.loads(sys.stdin.buffer.read())
modules = [
    compile(source.encode(), path, 'exec', dont_inherit=True, optimize=optimize)
    for path, source in sources
]
references = []
for module, qualname, line, sites in requested:
    found = [
        code for code in codes(modules[module])
        if code.co_qualname == qualname and code.co_firstlineno == line
    ]
    if len(found) == 1:
        references.append([list(marshal.dumps(found[0])), place(found[0], sites)])
    else:
        references.append(None)
release = [*sys.version_info[:2], sysconfig.get_config_var('Py_GIL_DISABLED') == 1]
print(json.dumps([release, references]))
