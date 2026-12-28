import ast

METHOD_DESCRIPTORS = ("__new__", "__init_subclass__", "__class_getitem__")


def install(marker, bind):
    marker.wrap = lambda index: lambda function: bind(index, function)


def decorate(tree, indices, key):
    bound = set()
    for stmt in tree.body:
        if isinstance(stmt, ast.FunctionDef):
            bind(stmt, indices, key, False, bound)
        elif isinstance(stmt, ast.ClassDef):
            for member in stmt.body:
                if isinstance(member, ast.FunctionDef):
                    bind(member, indices, key, True, bound)
    if bound != set(indices.values()):
        raise ImportError("a compiled function is not bound to its definition")
    return tree


def bind(node, indices, key, method, bound):
    index = indices.get(node.lineno)
    if index is None:
        return
    bound.add(index)
    first = node.decorator_list[0] if node.decorator_list else node
    wrap = call(attribute(name(key, node), "wrap", node), [constant(index, node)], node)
    node.decorator_list.append(wrap)
    if method and node.name in METHOD_DESCRIPTORS:
        marker = attribute(name(key, first), "implicit", first)
        node.decorator_list.insert(0, marker)


def name(key, at):
    return located(ast.Name(id=key, ctx=ast.Load()), at)


def attribute(value, attr, at):
    return located(ast.Attribute(value=value, attr=attr, ctx=ast.Load()), at)


def constant(value, at):
    return located(ast.Constant(value=value), at)


def call(func, args, at):
    return located(ast.Call(func=func, args=args, keywords=[]), at)


def located(node, at):
    for child in ast.walk(node):
        ast.copy_location(child, at)
    return node
