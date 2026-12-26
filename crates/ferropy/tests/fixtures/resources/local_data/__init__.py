from importlib.resources import files


def read_data():
    return files(__package__).joinpath("names.txt").read_text().strip()
