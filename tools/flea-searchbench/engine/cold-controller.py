"""Compatibility entry point for the shared same-host cold controller."""
from pathlib import Path
import runpy


def main():
    helper = Path(__file__).resolve().parents[1] / 'cold-controller.py'
    return runpy.run_path(str(helper))['main']()


if __name__ == '__main__':
    raise SystemExit(main())
