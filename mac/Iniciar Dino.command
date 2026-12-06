#!/bin/bash
# Doble clic en Finder: revisa lo que falte, lo instala y abre Dino.
cd "$(dirname "$0")" || exit 1
xattr -dr com.apple.quarantine . 2>/dev/null || true
bash ./iniciar.sh "$@"
status=$?
if [ "$status" -ne 0 ]; then
  echo ""
  read -r -p "Pulsa Enter para cerrar esta ventana..." _
  exit "$status"
fi
(sleep 2; osascript -e 'tell application "Terminal" to close (every window whose name contains "Iniciar Dino")' >/dev/null 2>&1) &
exit 0
