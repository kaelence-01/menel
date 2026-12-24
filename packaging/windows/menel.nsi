; MENEL Setup: per-user Windows installer (ADR-0011). Compiled on Linux with NSIS 3:
;   scripts/build-setup.sh STAGE_DIR VERSION OUT_FILE
; Path and WSL guest work is done by the installed menel-cli, not by this script.

Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show
ShowUninstDetails show

!ifndef VERSION
  !error "VERSION is required: makensis -DVERSION=x.y.z -DSTAGE=dir -DOUTFILE=file menel.nsi (use scripts/build-setup.sh)"
!endif
!ifndef STAGE
  !error "STAGE is required: makensis -DVERSION=x.y.z -DSTAGE=dir -DOUTFILE=file menel.nsi (use scripts/build-setup.sh)"
!endif
!ifndef OUTFILE
  !error "OUTFILE is required: makensis -DVERSION=x.y.z -DSTAGE=dir -DOUTFILE=file menel.nsi (use scripts/build-setup.sh)"
!endif
!ifndef ICON
  !error "ICON is required: makensis -DICON=file.ico ... menel.nsi (use scripts/build-setup.sh)"
!endif

!include "MUI2.nsh"
!include "x64.nsh"
!include "WinVer.nsh"
!include "FileFunc.nsh"

Name "MENEL"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\menel"
BrandingText "MENEL ${VERSION}"

VIProductVersion "${VERSION}.0"
VIFileVersion "${VERSION}.0"

!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\MENEL"

; The icon menel.exe embeds (make icon); shortcuts and Settings → Apps take it from menel.exe.
!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"

!define MUI_WELCOMEPAGE_TEXT "$(WelcomeText)"
!define MUI_PAGE_CUSTOMFUNCTION_SHOW WelcomeShow
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
; Launched through Explorer, which has seen the Path change, so the first sessions find menel-cli.
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION LaunchMenel
!define MUI_FINISHPAGE_RUN_TEXT "$(LaunchText)"
!define MUI_FINISHPAGE_SHOWREADME ""
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(DesktopShortcut)"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateDesktopShortcut
!insertmacro MUI_PAGE_FINISH

!define MUI_UNCONFIRMPAGE_TEXT_TOP "$(UninstallText)"
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Spanish"

VIAddVersionKey /LANG=${LANG_ENGLISH} "ProductName" "MENEL"
VIAddVersionKey /LANG=${LANG_ENGLISH} "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "FileDescription" "MENEL Setup"
VIAddVersionKey /LANG=${LANG_ENGLISH} "LegalCopyright" "Apache-2.0"
VIAddVersionKey /LANG=${LANG_SPANISH} "ProductName" "MENEL"
VIAddVersionKey /LANG=${LANG_SPANISH} "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_SPANISH} "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_SPANISH} "FileDescription" "MENEL Setup"
VIAddVersionKey /LANG=${LANG_SPANISH} "LegalCopyright" "Apache-2.0"

LangString WelcomeText ${LANG_ENGLISH} "This will install MENEL ${VERSION}, the agent-native terminal, for your Windows user. No administrator rights are needed.$\r$\n$\r$\nClick Install to continue."
LangString WelcomeText ${LANG_SPANISH} "Se instalará MENEL ${VERSION}, la terminal para agentes, para tu usuario de Windows. No hace falta ser administrador.$\r$\n$\r$\nPulsa Instalar para continuar."
LangString HostRunning ${LANG_ENGLISH} "MENEL is running. To continue, its session host will be stopped and its open sessions will end."
LangString HostRunning ${LANG_SPANISH} "MENEL está en ejecución. Para continuar se detendrá su host de sesiones y se cerrarán las sesiones abiertas."
LangString GuestDetail ${LANG_ENGLISH} "Installing the WSL part..."
LangString GuestDetail ${LANG_SPANISH} "Instalando la parte de WSL..."
LangString GuestFailedTop ${LANG_ENGLISH} "MENEL is installed, but its WSL part could not be installed:"
LangString GuestFailedTop ${LANG_SPANISH} "MENEL está instalado, pero no se pudo instalar su parte de WSL:"
LangString GuestFailedBottom ${LANG_ENGLISH} "Windows sessions work. WSL sessions need it: install WSL and run this setup again."
LangString GuestFailedBottom ${LANG_SPANISH} "Las sesiones de Windows funcionan. Las de WSL la necesitan: instala WSL y vuelve a ejecutar este instalador."
LangString PathFailed ${LANG_ENGLISH} "Could not add MENEL to your Path:"
LangString PathFailed ${LANG_SPANISH} "No se pudo añadir MENEL a tu Path:"
LangString DesktopShortcut ${LANG_ENGLISH} "Create a desktop shortcut"
LangString DesktopShortcut ${LANG_SPANISH} "Crear un acceso directo en el escritorio"
LangString LaunchText ${LANG_ENGLISH} "Launch MENEL"
LangString LaunchText ${LANG_SPANISH} "Abrir MENEL"
LangString NeedsX64 ${LANG_ENGLISH} "MENEL needs 64-bit Windows 10 or later."
LangString NeedsX64 ${LANG_SPANISH} "MENEL necesita Windows 10 o posterior de 64 bits."
LangString UninstallText ${LANG_ENGLISH} "MENEL will be removed and its open sessions will end. Your settings and your list of sessions are kept."
LangString UninstallText ${LANG_SPANISH} "Se quitará MENEL y se cerrarán sus sesiones abiertas. Tu configuración y tu lista de sesiones se conservan."
LangString CloseMenel ${LANG_ENGLISH} "Close every MENEL window, then click Retry."
LangString CloseMenel ${LANG_SPANISH} "Cierra todas las ventanas de MENEL y pulsa Reintentar."
LangString StoppingHost ${LANG_ENGLISH} "Stopping the session host..."
LangString StoppingHost ${LANG_SPANISH} "Deteniendo el host de sesiones..."
LangString UpdatingPath ${LANG_ENGLISH} "Removing MENEL from your Path..."
LangString UpdatingPath ${LANG_SPANISH} "Quitando MENEL de tu Path..."
LangString RemovingFiles ${LANG_ENGLISH} "Removing the program files..."
LangString RemovingFiles ${LANG_SPANISH} "Quitando los archivos del programa..."

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP "$(NeedsX64)" /SD IDOK
    Abort
  ${EndIf}
  SetShellVarContext current
FunctionEnd

Function un.onInit
  SetShellVarContext current
FunctionEnd

Function WelcomeShow
  GetDlgItem $0 $HWNDPARENT 1
  SendMessage $0 ${WM_SETTEXT} 0 "STR:$(^InstallBtn)"
FunctionEnd

Function LaunchMenel
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\bin\menel.exe"'
FunctionEnd

Function CreateDesktopShortcut
  CreateShortcut "$DESKTOP\MENEL.lnk" "$INSTDIR\bin\menel.exe"
FunctionEnd

; Moves a running program aside (Windows allows renaming a running exe) and copies the new one.
!macro InstallProgram NAME
  Delete "$INSTDIR\bin\${NAME}.setup.old"
  IfFileExists "$INSTDIR\bin\${NAME}" 0 +2
    Rename "$INSTDIR\bin\${NAME}" "$INSTDIR\bin\${NAME}.setup.old"
  File "${STAGE}\${NAME}"
!macroend

Section "MENEL"
  ; In-place update: a running host must stop first because its sessions end.
  IfFileExists "$INSTDIR\bin\menel-cli.exe" 0 programs
    nsExec::ExecToStack '"$INSTDIR\bin\menel-cli.exe" ls'
    Pop $0
    Pop $1
    StrCmp $0 "0" 0 programs
      MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "$(HostRunning)" /SD IDOK IDOK +2
        Abort
      nsExec::ExecToStack '"$INSTDIR\bin\menel-cli.exe" shutdown'
      Pop $0
      Pop $1
  programs:

  SetOutPath "$INSTDIR\bin"
  !insertmacro InstallProgram "menel.exe"
  !insertmacro InstallProgram "menel-host.exe"
  !insertmacro InstallProgram "menel-cli.exe"
  ; Kept on Windows: the host installs it into distros added later.
  File "${STAGE}\menel-guest"

  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "MENEL"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "MENEL"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\bin\menel.exe"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegStr HKCU "${UNINST_KEY}" "URLInfoAbout" "https://github.com/kaelence-01/menel"
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR\bin" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" $0

  CreateShortcut "$SMPROGRAMS\MENEL.lnk" "$INSTDIR\bin\menel.exe"

  nsExec::ExecToStack '"$INSTDIR\bin\menel-cli.exe" setup path add "$INSTDIR\bin"'
  Pop $0
  Pop $1
  StrCmp $0 "0" +2 0
    DetailPrint "$(PathFailed) $1"

  DetailPrint "$(GuestDetail)"
  nsExec::ExecToStack /TIMEOUT=300000 '"$INSTDIR\bin\menel-cli.exe" setup guest "$INSTDIR\bin\menel-guest"'
  Pop $0
  Pop $1
  ; Printed on success too: it names any distro that failed.
  DetailPrint "$1"
  StrCmp $0 "0" guestdone 0
    MessageBox MB_ICONINFORMATION "$(GuestFailedTop)$\r$\n$\r$\n$1$\r$\n$\r$\n$(GuestFailedBottom)" /SD IDOK
  guestdone:
SectionEnd

Section "Uninstall"
  ; An open window starts a new host 2 s after losing its own, which keeps the binaries busy and
  ; makes `shutdown` wait for its whole timeout: it must close first. A running exe cannot be
  ; opened for writing, which is how an open window is detected.
  closeui:
  IfFileExists "$INSTDIR\bin\menel.exe" 0 uiclosed
  ClearErrors
  FileOpen $0 "$INSTDIR\bin\menel.exe" a
  IfErrors 0 uifree
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(CloseMenel)" /SD IDCANCEL IDRETRY closeui
    Abort
  uifree:
  FileClose $0
  uiclosed:

  DetailPrint "$(StoppingHost)"
  nsExec::ExecToStack '"$INSTDIR\bin\menel-cli.exe" shutdown'
  Pop $0
  Pop $1
  DetailPrint "$(UpdatingPath)"
  nsExec::ExecToStack '"$INSTDIR\bin\menel-cli.exe" setup path remove "$INSTDIR\bin"'
  Pop $0
  Pop $1

  DetailPrint "$(RemovingFiles)"
  retry:
  Delete "$INSTDIR\bin\menel.exe"
  Delete "$INSTDIR\bin\menel-host.exe"
  Delete "$INSTDIR\bin\menel-cli.exe"
  Delete "$INSTDIR\bin\menel-guest"
  ; Leftovers of in-app updates; any of them keeps `bin` from being removed.
  Delete "$INSTDIR\bin\*.old"
  Delete "$INSTDIR\bin\*.new"
  IfFileExists "$INSTDIR\bin\menel.exe" 0 removed
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(CloseMenel)" /SD IDCANCEL IDRETRY retry
  removed:

  ; Never RMDir /r: %LOCALAPPDATA%\menel also holds the host's state.json.
  RMDir "$INSTDIR\bin"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\MENEL.lnk"
  Delete "$DESKTOP\MENEL.lnk"
  DeleteRegKey HKCU "${UNINST_KEY}"
SectionEnd
