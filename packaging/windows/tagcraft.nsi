; TagCraft installer for Windows (NSIS 3; installs the 64-bit TagCraft). Built by packaging/windows/package.sh:
;   makensis -DVERSION=<version> -DSTAGE=<folder with TagCraft.exe, docs, licenses> -DOUTFILE=<installer.exe> tagcraft.nsi
; Installs for the current user (no administrator rights needed) into
; %LOCALAPPDATA%\Programs\TagCraft, with a Start menu entry, an "Open with" entry for PDF files
; and an uninstaller in Settings > Apps.

Unicode true
SetCompressor /SOLID lzma
; The installer itself is 64-bit where this NSIS has the 64-bit stubs (Linux packages of NSIS
; do), else 32-bit (NSIS's own Windows release has only those). Either installs the same
; 64-bit TagCraft.exe into the same folder.
!if /FileExists "${NSISDIR}\Stubs\lzma_solid-amd64-unicode"
  Target amd64-unicode
!endif
RequestExecutionLevel user
ManifestDPIAware true

!include "MUI2.nsh"

!ifndef VERSION
  !error "pass -DVERSION=x.y.z"
!endif
!ifndef STAGE
  !error "pass -DSTAGE=<folder>"
!endif
!ifndef OUTFILE
  !define OUTFILE "TagCraft-${VERSION}-setup.exe"
!endif

!define APP "TagCraft"
!define EXE "TagCraft.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\TagCraft"

Name "${APP} ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\TagCraft"
InstallDirRegKey HKCU "Software\TagCraft" "InstallDir"
BrandingText "TagCraft ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "TagCraft"
VIAddVersionKey "FileDescription" "TagCraft installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "BlindCraftTeam"
VIAddVersionKey "LegalCopyright" "Apache License 2.0"

!define MUI_ICON "tagcraft.ico"
!define MUI_UNICON "tagcraft.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Start TagCraft"
!define MUI_FINISHPAGE_SHOWREADME "$INSTDIR\docs\MANUAL.html"
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Open the Getting Started manual"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${STAGE}\licenses\LICENSE.txt"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "TagCraft" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "${STAGE}\${EXE}"
  File "${STAGE}\README.txt"
  SetOutPath "$INSTDIR\docs"
  File /r "${STAGE}\docs\*.*"
  SetOutPath "$INSTDIR\licenses"
  File /r "${STAGE}\licenses\*.*"
  SetOutPath "$INSTDIR"

  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\TagCraft" "InstallDir" "$INSTDIR"

  ; Start menu
  CreateShortCut "$SMPROGRAMS\TagCraft.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}" 0 SW_SHOWNORMAL "" "PDF accessibility editor"

  ; "Open with" for PDF and Word files (does not change the default program of either)
  WriteRegStr HKCU "Software\Classes\Applications\${EXE}" "FriendlyAppName" "TagCraft"
  WriteRegStr HKCU "Software\Classes\Applications\${EXE}\DefaultIcon" "" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "Software\Classes\Applications\${EXE}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  WriteRegStr HKCU "Software\Classes\Applications\${EXE}\SupportedTypes" ".pdf" ""
  WriteRegStr HKCU "Software\Classes\.pdf\OpenWithList\${EXE}" "" ""
  !macro WordType EXT
    WriteRegStr HKCU "Software\Classes\Applications\${EXE}\SupportedTypes" "${EXT}" ""
    WriteRegStr HKCU "Software\Classes\${EXT}\OpenWithList\${EXE}" "" ""
  !macroend
  !insertmacro WordType ".docx"
  !insertmacro WordType ".docm"
  !insertmacro WordType ".dotx"
  !insertmacro WordType ".dotm"
  !insertmacro WordType ".doc"
  !insertmacro WordType ".dot"
  !insertmacro WordType ".rtf"

  ; Settings > Apps
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "TagCraft"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "BlindCraftTeam"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "URLInfoAbout" "https://github.com/BlindCraftTeam/tagcraft"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Delete "$SMPROGRAMS\TagCraft.lnk"
  DeleteRegKey HKCU "Software\Classes\Applications\${EXE}"
  DeleteRegValue HKCU "Software\Classes\.pdf\OpenWithList\${EXE}" ""
  DeleteRegKey HKCU "Software\Classes\.pdf\OpenWithList\${EXE}"
  DeleteRegKey HKCU "Software\Classes\.docx\OpenWithList\${EXE}"
  DeleteRegKey HKCU "Software\Classes\.docm\OpenWithList\${EXE}"
  DeleteRegKey HKCU "Software\Classes\.dotx\OpenWithList\${EXE}"
  DeleteRegKey HKCU "Software\Classes\.dotm\OpenWithList\${EXE}"
  DeleteRegKey HKCU "Software\Classes\.doc\OpenWithList\${EXE}"
  DeleteRegKey HKCU "Software\Classes\.dot\OpenWithList\${EXE}"
  DeleteRegKey HKCU "Software\Classes\.rtf\OpenWithList\${EXE}"
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\TagCraft"
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\README.txt"
  RMDir /r "$INSTDIR\docs"
  RMDir /r "$INSTDIR\licenses"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  ; downloaded OCR languages stay in %LOCALAPPDATA%\TagCraft (the user's own data)
SectionEnd
