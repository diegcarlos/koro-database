#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

if [[ -z "${APP_VERSION:-}" ]]; then
    APP_VERSION="$(sed -nE 's/^version = "([^"]+)"/\1/p' Cargo.toml | head -n1)"
fi
APP_VERSION="${APP_VERSION#v}"

BIN_PATH="${BIN_PATH:-target/release/rust-dbeaver}"
OUT_DIR="target/appimage"
APPDIR="${OUT_DIR}/KORO.AppDir"
OUTPUT_APPIMAGE="${OUT_DIR}/koro-database-studio-${APP_VERSION}-x86_64.AppImage"

if [[ ! -f "${BIN_PATH}" ]]; then
    echo "Binário não encontrado em ${BIN_PATH}. Execute 'cargo build --release -p rust_dbeaver_app' primeiro." >&2
    exit 1
fi

rm -rf "${APPDIR}" "${OUTPUT_APPIMAGE}"
mkdir -p "${APPDIR}/usr/bin"

cp "${BIN_PATH}" "${APPDIR}/usr/bin/koro-database-studio"
chmod 755 "${APPDIR}/usr/bin/koro-database-studio"

cat > "${APPDIR}/AppRun" << 'EOF'
#!/usr/bin/env bash
set -euo pipefail
HERE="$(dirname "$(readlink -f "$0")")"
exec "${HERE}/usr/bin/koro-database-studio" "$@"
EOF
chmod 755 "${APPDIR}/AppRun"

cat > "${APPDIR}/koro-database-studio.desktop" << 'EOF'
[Desktop Entry]
Name=KORO - Database Studio
GenericName=Database Studio
Comment=Cliente SQL e gerenciador de bancos de dados nativo em Rust e GPUI
Exec=koro-database-studio
Icon=koro-database-studio
StartupWMClass=koro-database-studio
Type=Application
Terminal=false
Categories=Development;Database;
Keywords=sql;database;postgres;mysql;mariadb;sqlite;firebird;sqlserver;oracle;dbeaver;koro;
EOF

cp "assets/logos/ico.png" "${APPDIR}/koro-database-studio.png"
cp "assets/logos/ico.png" "${APPDIR}/.DirIcon"

APPIMAGETOOL="${APPIMAGETOOL:-appimagetool}"
if ! command -v "${APPIMAGETOOL}" >/dev/null 2>&1; then
    echo "appimagetool não encontrado no PATH." >&2
    exit 1
fi

echo "Gerando ${OUTPUT_APPIMAGE}..."
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "${APPIMAGETOOL}" --appimage-extract-and-run "${APPDIR}" "${OUTPUT_APPIMAGE}"

ls -lh "${OUTPUT_APPIMAGE}"
