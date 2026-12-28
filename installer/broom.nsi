; Built by installer/build.sh, which passes VERSION.
Unicode true
!include MUI2.nsh
!include FileFunc.nsh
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

; Broom starts this with /S /RELAUNCH to update itself, then closes. Wait for it to let go of its file.
Function WaitForBroom
  StrCpy $0 0
  loop:
    IfFileExists "$INSTDIR\Broom.exe" 0 done
    ClearErrors
    FileOpen $1 "$INSTDIR\Broom.exe" a
    IfErrors 0 free
    IntOp $0 $0 + 1
    IntCmp $0 60 stuck 0 stuck
    Sleep 500
    Goto loop
  free:
    FileClose $1
    Goto done
  stuck:
    MessageBox MB_OK|MB_ICONEXCLAMATION "Broom is still open. Close it, then run this installer again." /SD IDOK
    SetErrorLevel 2
    Quit
  done:
FunctionEnd

Section "Install"
  Call WaitForBroom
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
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/RELAUNCH" $1
  IfErrors +3
    SetOutPath "$TEMP" ; so Broom doesn't hold its own folder open
    Exec '"$INSTDIR\Broom.exe"'
SectionEnd

Section "Uninstall"
  ; Saved installers, saved registry entries and the quarantine folder belong to the user and stay.
  nsExec::Exec 'schtasks /Delete /F /TN "Broom weekly clean"'
  Delete "$SMPROGRAMS\Broom.lnk"
  Delete "$INSTDIR\Broom.exe"
  Delete "$INSTDIR\Gabarito-OFL.txt"
  Delete "$INSTDIR\Figtree-OFL.txt"
  Delete "$INSTDIR\Uninstall.exe"
  SetOutPath "$TEMP"
  RMDir "$INSTDIR"
  Delete "$LOCALAPPDATA\Broom\last-weekly-clean.txt"
  Delete "$LOCALAPPDATA\Broom\name.txt"
  Delete "$LOCALAPPDATA\Broom\settings.txt"
  Delete "$LOCALAPPDATA\Broom\projects.txt"
  Delete "$LOCALAPPDATA\Broom\photos.txt"
  Delete "$LOCALAPPDATA\Broom\version.txt"
  Delete "$LOCALAPPDATA\Broom\last-update-check.txt"
  Delete "$LOCALAPPDATA\Broom\last-error.txt"
  RMDir /r "$LOCALAPPDATA\Broom\update"
  RMDir "$LOCALAPPDATA\Broom\registry-backups" ; only if empty
  RMDir "$LOCALAPPDATA\Broom"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
