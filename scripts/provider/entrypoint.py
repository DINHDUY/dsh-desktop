"""Pinned standalone compose entrypoint; Python is bundled by PyInstaller."""
from podman_compose import main

if __name__ == "__main__":
    main()
