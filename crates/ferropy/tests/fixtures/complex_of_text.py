from collections.abc import Callable


def apply(convert: Callable[[str], complex], text: str) -> complex:
    return convert(text)


def show(text: str) -> None:
    try:
        z = complex(text)
        print(repr(z), repr(z.real), repr(z.imag))
    except ValueError:
        print("ValueError")


for text in [
    "1", "-2.5", "3j", "3J", "j", "+j", "-j", "1+j", "1-J", "1+2j", "-1.5-2.5j",
    "1e5+2e-3j", "1e+5j", "1E-5-1E+5j", "1e5", "-1e-5j", "1e+5-j", ".5+5.j",
    "nan", "infj", "-inf+nanj", "-infinity-Infinityj", "1e400-1e400j", "nanj",
    "0", "-0j", "-0.0-0.0j", "1_0+2_0.5j", "(1+2j)", " ( 1+2j )\t", "(3)", "(j)",
    " 1+2j\n", "\u0661+\u0662j", "\u20031j", "(\u20031+\u0661j)",
    "", " ", "()", "+", "-", "1+", "1+2", "2j+1", "1+2i", "1 + 2j", "1+ 2j",
    "1 j", "1++2j", "1+-2j", "+-j", "1jj", "jj", "1+2j3", "e5j", "1e+j", "1e5e5j",
    "((1))", "(1", "1)", "(1)j", "1_+2j", "_1j", "1_j", "1__0j", "0x1j", "1\x00",
    "\x1c1j", "nan(1)j", "1+infin", "i", "1e5+", "1e5+-3j", "1e-5e-5j",
]:
    show(text)
print(repr(apply(complex, "1-2j")))
print(repr(complex("1" + "j") * 2))
