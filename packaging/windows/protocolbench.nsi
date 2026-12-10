; Protocol Bench - Windows installer (NSIS 3.x), built natively on Linux.
;
; Run via packaging/windows/build-installer.sh (cross-compiles, stages dist/win-staging, makensis).
;
; Install scope: per-user by default (%LOCALAPPDATA%\Programs\Protocol Bench, no admin prompt) because
; the service and UI are plain exes the user may want to replace without admin rights.
; The first page lets the user pick "all users" (UAC) if IT wants it.
; User data is kept on uninstall: settings / ipc.json in the per-user config folder, projects in
; Documents\Protocol Bench (the templates are copied there on first start).

Unicode true
!ifndef APP_VERSION
  !define APP_VERSION "0.0.0"
!endif
!ifndef STAGE_DIR
  !define STAGE_DIR "..\..\dist\win-staging"
!endif
!ifndef OUT_DIR
  !define OUT_DIR "..\..\dist"
!endif

!define APP_NAME      "Protocol Bench"
!define APP_PUBLISHER "Agile Automation"
!define SERVICE_EXE "pb-service.exe"
!define APP_URL       "https://agileautomation.ca"
!define APP_EXE       "protocol-bench.exe"
!define UNINST_KEY    "Software\Microsoft\Windows\CurrentVersion\Uninstall\ProtocolBench"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "${OUT_DIR}\ProtocolBench-${APP_VERSION}-setup-x64.exe"
SetCompressor /SOLID lzma
RequestExecutionLevel user
ManifestDPIAware true
BrandingText "${APP_PUBLISHER}"

VIProductVersion "${APP_VERSION}.0"
VIAddVersionKey "ProductName"     "${APP_NAME}"
VIAddVersionKey "CompanyName"     "${APP_PUBLISHER}"
VIAddVersionKey "FileDescription" "${APP_NAME} Setup"
VIAddVersionKey "FileVersion"     "${APP_VERSION}"
VIAddVersionKey "ProductVersion"  "${APP_VERSION}"
VIAddVersionKey "LegalCopyright"  "Copyright (C) ${APP_PUBLISHER}. All rights reserved."

; --- per-user by default, all-users optional --------------------------------------------------
!define MULTIUSER_EXECUTIONLEVEL Highest
!define MULTIUSER_MUI
!define MULTIUSER_INSTALLMODE_COMMANDLINE
!define MULTIUSER_USE_PROGRAMFILES64
!define MULTIUSER_INSTALLMODE_DEFAULT_CURRENTUSER
!define MULTIUSER_INSTALLMODE_INSTDIR "${APP_NAME}"
!define MULTIUSER_INSTALLMODE_INSTDIR_REGISTRY_KEY "${UNINST_KEY}"
!define MULTIUSER_INSTALLMODE_INSTDIR_REGISTRY_VALUENAME "InstallLocation"
!define MULTIUSER_INSTALLMODE_DEFAULT_REGISTRY_KEY "${UNINST_KEY}"
!define MULTIUSER_INSTALLMODE_DEFAULT_REGISTRY_VALUENAME "InstallLocation"
!include MultiUser.nsh
!include MUI2.nsh
!include x64.nsh

; --- look and feel ----------------------------------------------------------------------------
!define MUI_ICON   "app.ico"
!define MUI_UNICON "app.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP   "wizard-sidebar-100.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "wizard-sidebar-100.bmp"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\protocol-bench-start.cmd"
!define MUI_FINISHPAGE_RUN_NOTCHECKED
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${APP_NAME}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MULTIUSER_PAGE_INSTALLMODE
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "${APP_NAME} requires 64-bit Windows 10 or later."
    Abort
  ${EndIf}
  !insertmacro MULTIUSER_INIT
FunctionEnd

Function un.onInit
  !insertmacro MULTIUSER_UNINIT
FunctionEnd

; --- install ----------------------------------------------------------------------------------
Section "${APP_NAME}" SecMain
  SectionIn RO
  ; A running service holds pb-service.exe and the pack DLLs open: stop it before replacing them.
  nsExec::Exec 'taskkill /F /IM ${SERVICE_EXE}'
  SetOutPath "$INSTDIR"
  File "${STAGE_DIR}\${APP_EXE}"
  File "${STAGE_DIR}\${SERVICE_EXE}"
  File "${STAGE_DIR}\protocol-bench-start.cmd"
  File "${STAGE_DIR}\app.ico"
  ; What this install holds (SHA-256 per file): the in-app updater compares it with each release.
  File "${STAGE_DIR}\manifest.json"
  ; Protocol packs (loaded by the service from <install>\modules). Packs a release dropped go.
  RMDir /r "$INSTDIR\modules"
  SetOutPath "$INSTDIR\modules"
  File "${STAGE_DIR}\modules\*.dll"
  ; Project templates (File > New from template; copied to Documents\Protocol Bench on first start).
  RMDir /r "$INSTDIR\templates"
  SetOutPath "$INSTDIR\templates"
  File "${STAGE_DIR}\templates\*.json"
  ; Leftovers: demo projects shipped by earlier installers, and old update backups.
  RMDir /r "$INSTDIR\projects"
  RMDir /r "$INSTDIR\.update-staging"
  Delete "$INSTDIR\*.bak"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  SetOutPath "$INSTDIR"
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\protocol-bench-start.cmd" "" "$INSTDIR\app.ico" 0 SW_SHOWMINIMIZED "" "Start the Protocol Bench service and UI"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk" "$INSTDIR\Uninstall.exe"

  WriteRegStr SHCTX "${UNINST_KEY}" "DisplayName"     "${APP_NAME}"
  WriteRegStr SHCTX "${UNINST_KEY}" "DisplayVersion"  "${APP_VERSION}"
  WriteRegStr SHCTX "${UNINST_KEY}" "Publisher"       "${APP_PUBLISHER}"
  WriteRegStr SHCTX "${UNINST_KEY}" "URLInfoAbout"    "${APP_URL}"
  WriteRegStr SHCTX "${UNINST_KEY}" "DisplayIcon"     "$INSTDIR\app.ico"
  WriteRegStr SHCTX "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr SHCTX "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe" /$MultiUser.InstallMode'
  WriteRegDWORD SHCTX "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD SHCTX "${UNINST_KEY}" "NoRepair" 1
SectionEnd

Section "Desktop shortcut" SecDesktop
  SetOutPath "$INSTDIR"
  CreateShortcut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\protocol-bench-start.cmd" "" "$INSTDIR\app.ico" 0 SW_SHOWMINIMIZED
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain}    "Protocol Bench, the service, the protocol packs and the project templates."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Add a shortcut to the desktop."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

; --- uninstall (user data is kept) ------------------------------------------------------------
Section "Uninstall"
  ; Stop a running service so its files can be removed.
  nsExec::Exec 'taskkill /F /IM ${SERVICE_EXE}'
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\${SERVICE_EXE}"
  Delete "$INSTDIR\protocol-bench-start.cmd"
  Delete "$INSTDIR\app.ico"
  Delete "$INSTDIR\manifest.json"
  Delete "$INSTDIR\*.bak"
  RMDir /r "$INSTDIR\modules"
  RMDir /r "$INSTDIR\templates"
  RMDir /r "$INSTDIR\projects"
  RMDir /r "$INSTDIR\.update-staging"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"
  Delete "$DESKTOP\${APP_NAME}.lnk"

  DeleteRegKey SHCTX "${UNINST_KEY}"
SectionEnd
