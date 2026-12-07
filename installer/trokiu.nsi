; Instalador de Trokiu (se compila en Linux con makensis)
Unicode true
!include "MUI2.nsh"

!define APP "Trokiu"
!ifndef VERSION
  !define VERSION "0.9.10"
!endif
!define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\Trokiu"

Name "${APP}"
OutFile "../dist/TrokiuSetup-${VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\Trokiu"
InstallDirRegKey HKCU "Software\Trokiu" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "Trokiu ${VERSION}"

!define MUI_ICON "../crates/client/assets/trokiu.ico"
!define MUI_UNICON "../crates/client/assets/trokiu.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "sidebar.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "sidebar.bmp"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TITLE "Instalar Trokiu"
!define MUI_WELCOMEPAGE_TEXT "Trokiu es tu chat con servidores, canales y amigos, hecho para gastar muy poca memoria.$\r$\n$\r$\nNo necesita permisos de administrador.$\r$\n$\r$\nPulsa Siguiente para continuar."
!define MUI_FINISHPAGE_RUN "$INSTDIR\trokiu.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Abrir Trokiu ahora"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Spanish"

VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=${LANG_SPANISH} "ProductName" "Trokiu"
VIAddVersionKey /LANG=${LANG_SPANISH} "FileDescription" "Instalador de Trokiu"
VIAddVersionKey /LANG=${LANG_SPANISH} "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_SPANISH} "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_SPANISH} "CompanyName" "Trokiu"
VIAddVersionKey /LANG=${LANG_SPANISH} "LegalCopyright" "© 2026 Trokiu"

Section "Trokiu"
  ; Si está abierto, cerrarlo para poder actualizar
  nsExec::Exec '"$SYSDIR\taskkill.exe" /F /IM trokiu.exe'
  Sleep 300
  SetOutPath "$INSTDIR"
  File "../dist/trokiu.exe"
  WriteUninstaller "$INSTDIR\Desinstalar Trokiu.exe"

  CreateShortcut "$SMPROGRAMS\Trokiu.lnk" "$INSTDIR\trokiu.exe" "" "$INSTDIR\trokiu.exe" 0
  CreateShortcut "$DESKTOP\Trokiu.lnk" "$INSTDIR\trokiu.exe" "" "$INSTDIR\trokiu.exe" 0

  WriteRegStr HKCU "Software\Trokiu" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST}" "DisplayName" "Trokiu"
  WriteRegStr HKCU "${UNINST}" "DisplayIcon" "$INSTDIR\trokiu.exe"
  WriteRegStr HKCU "${UNINST}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST}" "Publisher" "Trokiu"
  WriteRegStr HKCU "${UNINST}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST}" "UninstallString" '"$INSTDIR\Desinstalar Trokiu.exe"'
  WriteRegStr HKCU "${UNINST}" "QuietUninstallString" '"$INSTDIR\Desinstalar Trokiu.exe" /S'
  WriteRegDWORD HKCU "${UNINST}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINST}" "EstimatedSize" 14000
  ; Actualización automática (instalador en silencio): volver a abrir Trokiu
  IfSilent 0 +2
  Exec '"$INSTDIR\trokiu.exe"'
SectionEnd

Section "Uninstall"
  nsExec::Exec '"$SYSDIR\taskkill.exe" /F /IM trokiu.exe'
  Sleep 300
  Delete "$INSTDIR\trokiu.exe"
  Delete "$INSTDIR\Desinstalar Trokiu.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Trokiu.lnk"
  Delete "$DESKTOP\Trokiu.lnk"
  DeleteRegKey HKCU "${UNINST}"
  DeleteRegKey HKCU "Software\Trokiu"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Trokiu"
  ; La sesión guardada (%APPDATA%\Trokiu) se conserva a propósito.
SectionEnd
