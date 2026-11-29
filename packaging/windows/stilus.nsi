; Stilus Windows installer (NSIS / MUI2)
; Build with:
;   makensis /DVERSION=0.0.1-alpha /DVI_VERSION=0.0.1.0 \
;            /DSRCDIR=<abs path to target\release> /DROOT=<abs repo path> \
;            /DOUTFILE=<abs output path> packaging\windows\stilus.nsi
; Requires stilus.exe, LICENSE, README*.md and assets\licenses to be present.

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!ifndef VI_VERSION
  !define VI_VERSION "0.0.0.0"
!endif
!ifndef SRCDIR
  !define SRCDIR "..\..\target\release"
!endif
!ifndef ROOT
  !define ROOT "..\.."
!endif
!ifndef OUTFILE
  !define OUTFILE "stilus-${VERSION}-windows-x86_64-setup.exe"
!endif

Name "Stilus"
Caption "Stilus ${VERSION} Setup"
BrandingText "Stilus ${VERSION}"
OutFile "${OUTFILE}"
Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
SetCompressorDictSize 64

RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Stilus"
InstallDirRegKey HKCU "Software\Stilus" "InstallDir"

VIProductVersion "${VI_VERSION}"
VIAddVersionKey "ProductName" "Stilus"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "Stilus Markdown editor installer"
VIAddVersionKey "CompanyName" "Stilus contributors"
VIAddVersionKey "LegalCopyright" "Copyright (C) 2026 Stilus contributors"

!define MUI_ICON "${ROOT}\assets\icons\stilus.ico"
!define MUI_UNICON "${ROOT}\assets\icons\stilus.ico"
!define MUI_ABORTWARNING

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${ROOT}\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\stilus.exe"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"

Section "Stilus (required)" SEC_MAIN
  SectionIn RO

  ReadRegStr $R0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Stilus" "UninstallString"
  ${If} $R0 != ""
    ExecWait '$R0 /S _?=$INSTDIR'
    Delete "$INSTDIR\Uninstall.exe"
  ${EndIf}

  SetOutPath "$INSTDIR"
  File "${SRCDIR}\stilus.exe"
  File "${ROOT}\LICENSE"
  File "${ROOT}\README.md"
  File "${ROOT}\README.zh-CN.md"
  SetOutPath "$INSTDIR\licenses"
  File /r "${ROOT}\assets\licenses\*.*"
  File "${ROOT}\THIRD_PARTY_NOTICES.txt"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateDirectory "$SMPROGRAMS\Stilus"
  CreateShortcut "$SMPROGRAMS\Stilus\Stilus.lnk" "$INSTDIR\stilus.exe"
  CreateShortcut "$SMPROGRAMS\Stilus\Uninstall Stilus.lnk" "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "Software\Stilus" "InstallDir" "$INSTDIR"

  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Stilus" "DisplayName" "Stilus"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Stilus" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Stilus" "Publisher" "Stilus contributors"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Stilus" "DisplayIcon" "$INSTDIR\stilus.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Stilus" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Stilus" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Stilus" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Stilus" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Stilus" "EstimatedSize" "$0"
SectionEnd

Section /o "Desktop shortcut" SEC_DESKTOP
  CreateShortcut "$DESKTOP\Stilus.lnk" "$INSTDIR\stilus.exe"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_MAIN} "Stilus application files, Start Menu shortcut and uninstaller."
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_DESKTOP} "Create a Stilus shortcut on the desktop."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  Delete "$DESKTOP\Stilus.lnk"
  Delete "$SMPROGRAMS\Stilus\Stilus.lnk"
  Delete "$SMPROGRAMS\Stilus\Uninstall Stilus.lnk"
  RMDir "$SMPROGRAMS\Stilus"

  RMDir /r "$INSTDIR"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Stilus"
  DeleteRegKey HKCU "Software\Stilus"
SectionEnd