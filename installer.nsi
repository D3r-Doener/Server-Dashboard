Unicode true
!include "MUI2.nsh"
!define NAME "Server Dashboard"
!ifndef SRC
!define SRC "/opt/twin/x86_64-pc-windows-gnu/release"
!endif
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\MiniPCDashboard"
Name "${NAME}"
OutFile "dist/Server-Dashboard-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\Server Dashboard"
RequestExecutionLevel user
SetCompressor /SOLID lzma
!define MUI_ICON "app/icons/icon.ico"
!define MUI_UNICON "app/icons/icon.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\minipc.exe"
!define MUI_LICENSEPAGE_CHECKBOX
!insertmacro MUI_PAGE_LICENSE "LICENSE"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "German"

Section
  nsExec::Exec 'taskkill /IM minipc.exe /F'
  Pop $0
  Sleep 500
  Delete "$SMPROGRAMS\Mini-PC Dashboard.lnk"
  Delete "$DESKTOP\Mini-PC Dashboard.lnk"
  Delete "$LOCALAPPDATA\Programs\MiniPC Dashboard\minipc.exe"
  Delete "$LOCALAPPDATA\Programs\MiniPC Dashboard\WebView2Loader.dll"
  Delete "$LOCALAPPDATA\Programs\MiniPC Dashboard\Deinstallieren.exe"
  Delete "$LOCALAPPDATA\Programs\MiniPC Dashboard\LIZENZEN.txt"
  RMDir "$LOCALAPPDATA\Programs\MiniPC Dashboard"
  Sleep 500
  SetOutPath "$INSTDIR"
  File "${SRC}/minipc.exe"
  File "${SRC}/WebView2Loader.dll"
  File "LIZENZEN.txt"
  File "LICENSE"
  WriteUninstaller "$INSTDIR\Deinstallieren.exe"
  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\minipc.exe"
  CreateShortcut "$DESKTOP\${NAME}.lnk" "$INSTDIR\minipc.exe"
  WriteRegStr HKCU "${UNKEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "1.13.0"
  WriteRegStr HKCU "${UNKEY}" "DisplayIcon" "$INSTDIR\minipc.exe"
  WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\Deinstallieren.exe"'
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\minipc.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\LIZENZEN.txt"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\Deinstallieren.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}.lnk"
  Delete "$DESKTOP\${NAME}.lnk"
  DeleteRegKey HKCU "${UNKEY}"
SectionEnd
