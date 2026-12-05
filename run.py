"""RecoilSim launcher. The simulator runs in the browser (the Rust engine, web/engine/); this
starts the small local server that hands it the game data. Python's standard library is all it needs.

    python run.py            -> opens the shooting range in your browser
    python run.py --port 9000 --no-browser
"""
import argparse
import sys

MIN_PY = (3, 9)


def main():
    if sys.version_info < MIN_PY:
        raise SystemExit(f"RecoilSim needs Python {MIN_PY[0]}.{MIN_PY[1]} or newer")
    parser = argparse.ArgumentParser(description="Roblox recoil simulator")
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--no-browser", action="store_true")
    parser.add_argument("--data", help="path to a game_data.json(.gz) file")
    args = parser.parse_args()
    from recoilsim.server import serve
    serve(port=args.port, open_browser=not args.no_browser, data_path=args.data)


if __name__ == "__main__":
    main()
