; Built by installer/build.sh, which passes VERSION.
Unicode true
!include MUI2.nsh
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Broom"
Name "Broom"
OutFile "..\dist\Broom-${VERSION}-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\Broom"
RequestExecutionLevel user
SetCompressor /SOLID lzma
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Broom"
VIAddVersionKey "FileDescription" "Broom installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" ""
!define MUI_ICON "..\assets\icon.ico"
!define MUI_UNICON "..\assets\icon.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Broom.exe"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "Install"
  SetOutPath "$INSTDIR"
  File "..\dist\Broom.exe"
  File "..\assets\fonts\Gabarito-OFL.txt"
  File "..\assets\fonts\Figtree-OFL.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Broom.lnk" "$INSTDIR\Broom.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Broom"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\Broom.exe"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" 6000
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  ; Saved installers and the quarantine folder belong to the user and stay.
  nsExec::Exec 'schtasks /Delete /F /TN "Broom weekly clean"'
  Delete "$SMPROGRAMS\Broom.lnk"
  Delete "$INSTDIR\Broom.exe"
  Delete "$INSTDIR\Gabarito-OFL.txt"
  Delete "$INSTDIR\Figtree-OFL.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$LOCALAPPDATA\Broom\last-weekly-clean.txt"
  Delete "$LOCALAPPDATA\Broom\name.txt"
  Delete "$LOCALAPPDATA\Broom\settings.txt"
  RMDir "$LOCALAPPDATA\Broom"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
