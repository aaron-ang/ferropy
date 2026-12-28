import pkg

print(pkg.f(), pkg.__name__, pkg.__package__, pkg.__spec__.name, pkg.__spec__.parent)
print([path.endswith("pkg") for path in pkg.__path__])
