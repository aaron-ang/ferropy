import tinydep

try:
    import tkinter, not_installed
except ImportError:
    pass

print("hooks", tinydep.double(2))
