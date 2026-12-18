; Skyfall setup EXE: per-user install (no admin prompt), Start Menu and
; Desktop shortcuts, uninstaller registered in Apps & features.
;
; Inputs (relative to this file):
;   ..\release\Skyfall-Portable\skyfall-app.exe
;   ..\release\Skyfall-Portable\skyfall-brain.exe
;   ..\release\Skyfall-Portable\WebView2Loader.dll
; Output:
;   ..\release\Skyfall-Setup-0.1.0.exe
;
; Build with: pwsh installer/build-setup.ps1

Unicode true
ManifestDPIAware true

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!define APP_NAME "Skyfall"
!define APP_VERSION "0.1.0"
!define APP_EXE "skyfall-app.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Skyfall"
!define WEBVIEW2_URL "https://developer.microsoft.com/microsoft-edge/webview2/"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "..\release\Skyfall-Setup-${APP_VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\Skyfall"
InstallDirRegKey HKCU "Software\Skyfall" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "Skyfall · MIT licensed"

VIProductVersion "0.1.0.0"
VIAddVersionKey "ProductName" "Skyfall"
VIAddVersionKey "CompanyName" "Skyfall"
VIAddVersionKey "LegalCopyright" "MIT License"
VIAddVersionKey "FileDescription" "Skyfall desktop agent installer"
VIAddVersionKey "FileVersion" "${APP_VERSION}"
VIAddVersionKey "ProductVersion" "${APP_VERSION}"

; ---------- wizard look ----------
!define MUI_ICON "..\client\crates\app-tauri\icons\icon.ico"
!define MUI_UNICON "..\client\crates\app-tauri\icons\icon.ico"
!define MUI_ABORTWARNING
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_BITMAP "assets\header.bmp"
!define MUI_HEADERIMAGE_UNBITMAP "assets\header.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP "assets\welcome.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "assets\welcome.bmp"

!define MUI_WELCOMEPAGE_TITLE "Install Skyfall"
!define MUI_WELCOMEPAGE_TEXT "This installs Skyfall on your PC.$\r$\n$\r$\nSkyfall is a desktop agent: type or speak a task, watch each step on screen, and approve anything risky before it happens. Your API keys stay in Windows Credential Manager.$\r$\n$\r$\nClick Next to continue."

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "..\LICENSE"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION "LaunchApp"
!define MUI_FINISHPAGE_RUN_TEXT "Launch Skyfall now"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

; ---------- helpers ----------
Function LaunchApp
  IfSilent done
  Exec '"$INSTDIR\${APP_EXE}"'
  done:
FunctionEnd

Function .onInit
  ; Close a running Skyfall so its files can be replaced.
  nsExec::ExecToStack '"$SYSDIR\tasklist.exe" /FI "IMAGENAME eq ${APP_EXE}" /NH'
  Pop $0
  Pop $1
  ${If} $1 != ""
  ${AndIf} $1 != "INFO: No tasks are running which match the specified criteria."
    IfSilent close
    MessageBox MB_OKCANCEL|MB_ICONINFORMATION "Skyfall is running. It will be closed to install the update." IDOK close
    Abort
    close:
    nsExec::ExecToStack '"$SYSDIR\taskkill.exe" /IM ${APP_EXE} /T /F'
    Pop $0
    Pop $1
    Sleep 800
  ${EndIf}
  ; The brain sidecar can outlive a force-quit app (orphaned processes lock
  ; skyfall-brain.exe), so always close it too before replacing files.
  nsExec::ExecToStack '"$SYSDIR\taskkill.exe" /IM skyfall-brain.exe /T /F'
  Pop $0
  Pop $1
  Sleep 400

  ; WebView2 is required to render the Skyfall window.
  ReadRegStr $2 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ReadRegStr $3 HKCU "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${If} $2 == ""
  ${AndIf} $3 == ""
    IfSilent done
    MessageBox MB_YESNO|MB_ICONEXCLAMATION "Skyfall needs the Microsoft Edge WebView2 runtime, which is not installed.$\r$\n$\r$\nOpen the official download page now?" IDNO done
    ExecShell "open" "${WEBVIEW2_URL}"
    Abort
  ${EndIf}
  done:
FunctionEnd

; ---------- install ----------
Section "Skyfall" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"

  File "..\release\Skyfall-Portable\skyfall-app.exe"
  File "..\release\Skyfall-Portable\skyfall-brain.exe"
  File "..\release\Skyfall-Portable\WebView2Loader.dll"
  File "..\README.md"
  File "..\LICENSE"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateDirectory "$SMPROGRAMS\Skyfall"
  CreateShortcut "$SMPROGRAMS\Skyfall\Skyfall.lnk" "$INSTDIR\${APP_EXE}"
  CreateShortcut "$SMPROGRAMS\Skyfall\Uninstall Skyfall.lnk" "$INSTDIR\uninstall.exe"
  CreateShortcut "$DESKTOP\Skyfall.lnk" "$INSTDIR\${APP_EXE}"

  WriteRegStr HKCU "Software\Skyfall" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "Skyfall"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" "$0"
SectionEnd

; ---------- uninstall ----------
Section "Uninstall"
  nsExec::ExecToStack '"$SYSDIR\taskkill.exe" /IM ${APP_EXE} /T /F'
  Pop $0
  Pop $1
  Sleep 500

  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\skyfall-brain.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\Skyfall\Skyfall.lnk"
  Delete "$SMPROGRAMS\Skyfall\Uninstall Skyfall.lnk"
  RMDir "$SMPROGRAMS\Skyfall"
  Delete "$DESKTOP\Skyfall.lnk"

  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\Skyfall"
SectionEnd
