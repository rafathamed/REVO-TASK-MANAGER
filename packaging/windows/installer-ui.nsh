; The installer's and uninstaller's pages, drawn here instead of with the
; Modern UI wizard. Installer: one page to install or upgrade, the progress
; page and a finish page. Uninstaller: a confirmation page, the progress page
; and a done page. Light or dark as Windows apps are set, in REVO's palette.
; Included by installer-template.nsi after the languages, so the strings can
; be per language. Text comes from locales/*/installer.json through bundle.mjs.
;
; Sizes are pixels at 96 DPI; REVOScale converts them for the window's DPI
; (the installer is per-monitor DPI aware). Registers: the macros use $R0–$R9
; as scratch; page functions keep their own values in $1–$7.

!include nsDialogs.nsh

; Window styles, combined here because System::Call cannot OR them.
!define REVO_TEXT 0x50000181 ; WS_CHILD | WS_VISIBLE | SS_CENTER | SS_NOTIFY | SS_NOPREFIX
!define REVO_LABEL 0x50000180 ; WS_CHILD | WS_VISIBLE | SS_NOTIFY | SS_NOPREFIX
!define REVO_PATH 0x50008180 ; … | SS_PATHELLIPSIS
!define REVO_BUTTON 0x50018080 ; WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_BITMAP | BS_FLAT
!define REVO_ICON 0x50000043 ; WS_CHILD | WS_VISIBLE | SS_ICON | SS_REALSIZECONTROL
!define REVO_CHECK 0x50010003 ; WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX
!define /ifndef SS_CENTER 0x1
!define /ifndef SS_PATHELLIPSIS 0x8000
!define /ifndef STM_SETICON 0x170
!define /ifndef STM_SETIMAGE 0x172
!define /ifndef PBM_SETBARCOLOR 0x409
!define /ifndef PBM_SETBKCOLOR 0x2001
!define /ifndef PBS_SMOOTH 0x1
!define /ifndef GWL_STYLE -16
!define /ifndef GWL_EXSTYLE -20

; ---- Strings ------------------------------------------------------------------


; ---- Theme --------------------------------------------------------------------

; REVO's palette (resources/theme.json). SetCtlColors takes colors only as
; constants, so each role is painted from one of two fixed sets; REVO's
; default accent is used rather than the Windows one, for the same reason.
!define REVO_LIGHT_BG ECEFF4
!define REVO_LIGHT_INK 1B1C22
!define REVO_LIGHT_INK2 5B5F6D
!define REVO_LIGHT_INK3 80848F
!define REVO_LIGHT_ACCENT 0067C0
!define REVO_LIGHT_ON_ACCENT FFFFFF
!define REVO_LIGHT_TRACK D5D9E2
!define REVO_DARK_BG 1C1D24
!define REVO_DARK_INK F1F2F6
!define REVO_DARK_INK2 A9ADBB
!define REVO_DARK_INK3 7A7E8F
!define REVO_DARK_ACCENT 4CC2FF
!define REVO_DARK_ON_ACCENT 00213B
!define REVO_DARK_TRACK 33353F

; Paints HWND in a ROLE: page, ink, ink2, ink3 or link. Text sits on the page
; color rather than a transparent background, which needs no repainting order.
!macro REVOPaint HWND ROLE
  ${If} $REVODark = 1
    !insertmacro REVOPaint_${ROLE} ${HWND} DARK
  ${Else}
    !insertmacro REVOPaint_${ROLE} ${HWND} LIGHT
  ${EndIf}
!macroend
!macro REVOPaint_page HWND T
  SetCtlColors ${HWND} ${REVO_${T}_INK} ${REVO_${T}_BG}
!macroend
!macro REVOPaint_ink HWND T
  SetCtlColors ${HWND} ${REVO_${T}_INK} ${REVO_${T}_BG}
!macroend
!macro REVOPaint_ink2 HWND T
  SetCtlColors ${HWND} ${REVO_${T}_INK2} ${REVO_${T}_BG}
!macroend
!macro REVOPaint_ink3 HWND T
  SetCtlColors ${HWND} ${REVO_${T}_INK3} ${REVO_${T}_BG}
!macroend
!macro REVOPaint_link HWND T
  SetCtlColors ${HWND} ${REVO_${T}_ACCENT} ${REVO_${T}_BG}
!macroend

Var REVODpi
Var REVOWidth ; page size at 96 DPI
Var REVOHeight
Var REVOInner ; page width less the side margins
Var REVODark
Var REVOClientWidth ; in pixels
Var REVOClientHeight
Var REVOBgRef ; palette colors as COLORREF (0x00BBGGRR), for drawing
Var REVOAccentRef
Var REVOOnAccentRef
Var REVOTrackRef
Var REVOInk3Ref
Var REVOFontHero
Var REVOFontTitle
Var REVOFontBody
Var REVOFontSmall
Var REVOFontButton
Var REVOCheckBox ; the page's check box (see REVOCheck)
Var REVOButtonBitmap
Var REVOMainButton
Var REVOButtonState
Var REVOHoverRef
Var REVOPressedRef

!macro REVOScale VAR VALUE
  IntOp ${VAR} ${VALUE} * $REVODpi
  IntOp ${VAR} ${VAR} / 96
!macroend
!define REVOScale "!insertmacro REVOScale"

; RRGGBB to a COLORREF (0x00BBGGRR).
!macro REVOColorRef VAR HEX
  IntOp $R8 0x${HEX} + 0
  IntOp $R9 $R8 & 0xFF
  IntOp $R9 $R9 << 16
  IntOp ${VAR} $R8 & 0xFF00
  IntOp ${VAR} ${VAR} | $R9
  IntOp $R8 $R8 >> 16
  IntOp ${VAR} ${VAR} | $R8
!macroend

; A font PX pixels high (at 96 DPI) in the language's face.
!macro REVOFont VAR PX WEIGHT
  ${REVOScale} $R0 ${PX}
  IntOp $R0 0 - $R0
  System::Call 'gdi32::CreateFontW(i R0, i 0, i 0, i 0, i ${WEIGHT}, i 0, i 0, i 0, i 1, i 0, i 0, i 5, i 0, w "$(REVOFace)") p .s'
  Pop ${VAR}
!macroend

; Calls or names one of the shared functions below, in the installer's or the
; uninstaller's copy as the code around it is.
!macro REVOCall NAME
  !ifdef __UNINSTALL__
    Call un.${NAME}
  !else
    Call ${NAME}
  !endif
!macroend
!macro REVOOnClick HWND NAME
  !ifdef __UNINSTALL__
    ${NSD_OnClick} ${HWND} un.${NAME}
  !else
    ${NSD_OnClick} ${HWND} ${NAME}
  !endif
!macroend

; ---- Controls -----------------------------------------------------------------

; OUT = a control at X, Y, W × H (pixels at 96 DPI). PARENT "dialog" puts it on
; the current nsDialogs page (so NSD_OnClick works); a window handle puts it
; on that window (a built-in page).
!macro REVOControl OUT PARENT CLASS STYLE EXSTYLE X Y W H TEXT FONT
  ${REVOScale} $R1 ${X}
  ${REVOScale} $R2 ${Y}
  ${REVOScale} $R3 ${W}
  ${REVOScale} $R4 ${H}
  !if "${PARENT}" == "dialog"
    nsDialogs::CreateControl ${CLASS} ${STYLE} ${EXSTYLE} $R1 $R2 $R3 $R4 "${TEXT}"
  !else
    System::Call 'user32::CreateWindowExW(i ${EXSTYLE}, w "${CLASS}", w "${TEXT}", i ${STYLE}, i R1, i R2, i R3, i R4, p ${PARENT}, p 0, p 0, p 0) p .s'
  !endif
  Pop ${OUT}
  !if "${FONT}" != "0"
    SendMessage ${OUT} ${WM_SETFONT} ${FONT} 1
  !endif
!macroend

; OUT = the width of TEXT in FONT, in pixels at 96 DPI.
!macro REVOTextWidth OUT TEXT FONT
  System::Call 'user32::GetDC(p 0) p .R7'
  System::Call 'gdi32::SelectObject(p R7, p ${FONT}) p .R8'
  StrLen $R9 "${TEXT}"
  System::Call '*(i, i) p .R6'
  System::Call 'gdi32::GetTextExtentPoint32W(p R7, w "${TEXT}", i R9, p R6)'
  System::Call '*$R6(i .R9)'
  System::Free $R6
  System::Call 'gdi32::SelectObject(p R7, p R8)'
  System::Call 'user32::ReleaseDC(p 0, p R7)'
  IntOp ${OUT} $R9 * 96
  IntOp ${OUT} ${OUT} / $REVODpi
!macroend

; A line of text centered on the page.
!macro REVOText OUT PARENT Y H TEXT FONT ROLE
  !insertmacro REVOControl ${OUT} ${PARENT} STATIC ${REVO_TEXT} 0 24 ${Y} $REVOInner ${H} "${TEXT}" ${FONT}
  !insertmacro REVOPaint ${OUT} ${ROLE}
!macroend

; A link-colored line of text centered at Y. nsDialogs draws a link's text
; from the control's left edge in a box 2 pixels wider than the text, so the
; control is that wide.
!macro REVOLink OUT Y TEXT
  !insertmacro REVOTextWidth $R5 "${TEXT}" $REVOFontBody
  IntOp $R5 $R5 + 2
  IntOp $R0 $REVOWidth - $R5
  IntOp $R0 $R0 / 2
  !insertmacro REVOControl ${OUT} dialog LINK ${__NSD_Link_STYLE} 0 $R0 ${Y} $R5 22 "${TEXT}" $REVOFontBody
  !insertmacro REVOPaint ${OUT} link
!macroend

; A native button keeps keyboard navigation, accessibility, pressed/focus/hot
; feedback. Its bitmap supplies the accent color and rounded face.
!macro REVOButton OUT Y W TEXT ENABLED
  IntOp $R0 $REVOWidth - ${W}
  IntOp $R0 $R0 / 2
  !insertmacro REVOControl ${OUT} dialog BUTTON ${REVO_BUTTON} 0 $R0 ${Y} ${W} 40 "${TEXT}" $REVOFontButton
  EnableWindow ${OUT} ${ENABLED}
  StrCpy $REVOMainButton ${OUT}
  StrCpy $REVOButtonState -1
  Push ${OUT}
  Push "${TEXT}"
  Push ${ENABLED}
  !insertmacro REVOCall REVODrawButton
  !ifdef __UNINSTALL__
    ${NSD_CreateTimer} un.REVOButtonFeedback 50
  !else
    ${NSD_CreateTimer} REVOButtonFeedback 50
  !endif
!macroend

; A check box with its label, centered together at Y; OUT is the box. A themed
; check box draws its own text color, so the label is a separate control, and
; clicking it toggles the box. The label has room to spare on its right, which
; the centering leaves out.
!macro REVOCheck OUT Y TEXT CHECKED
  !insertmacro REVOTextWidth $R5 "${TEXT}" $REVOFontBody
  IntOp $R0 $R5 + 24
  IntOp $R5 $R5 + 8
  IntOp $R0 $REVOWidth - $R0
  IntOp $R0 $R0 / 2
  IntOp $R6 ${Y} + 2
  !insertmacro REVOControl ${OUT} dialog BUTTON ${REVO_CHECK} 0 $R0 $R6 16 18 "" 0
  !insertmacro REVOPaint ${OUT} page
  ${If} $REVODark = 1
    System::Call 'uxtheme::SetWindowTheme(p ${OUT}, w "DarkMode_Explorer", p 0)'
  ${EndIf}
  ${If} ${CHECKED} = 1
    SendMessage ${OUT} ${BM_SETCHECK} ${BST_CHECKED} 0
  ${EndIf}
  StrCpy $REVOCheckBox ${OUT}
  IntOp $R0 $R0 + 24
  !insertmacro REVOControl $R6 dialog STATIC ${REVO_LABEL} 0 $R0 ${Y} $R5 22 "${TEXT}" $REVOFontBody
  !insertmacro REVOPaint $R6 ink2
  !insertmacro REVOOnClick $R6 REVOToggleCheck
!macroend

; The app icon, SIZE pixels square (at 96 DPI), centered at Y.
!macro REVOLogo OUT PARENT Y SIZE
  IntOp $R0 $REVOWidth - ${SIZE}
  IntOp $R0 $R0 / 2
  !insertmacro REVOControl ${OUT} ${PARENT} STATIC ${REVO_ICON} 0 $R0 ${Y} ${SIZE} ${SIZE} "" 0
  !insertmacro REVOPaint ${OUT} page
  ${REVOScale} $R6 ${SIZE}
  System::Call 'kernel32::GetModuleHandleW(p 0) p .R5'
  ; Resource 103 is the (un)installer icon, built from the app's icon.ico with all its sizes.
  System::Call 'user32::LoadImageW(p R5, i 103, i 1, i R6, i R6, i 0) p .R5'
  SendMessage ${OUT} ${STM_SETICON} $R5 0
!macroend

; ---- Shared functions -----------------------------------------------------------

!macro REVOSharedFunctions UN

Function ${UN}REVOLoadTheme
  System::Call 'user32::GetDpiForWindow(p $HWNDPARENT) i .s'
  Pop $REVODpi
  ${If} $REVODpi < 96
    StrCpy $REVODpi 96
  ${EndIf}

  ClearErrors
  ReadRegDWORD $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Themes\Personalize" "AppsUseLightTheme"
  ${If} ${Errors}
    StrCpy $0 1
  ${EndIf}
  ${If} $0 = 0
    StrCpy $REVODark 1
    !insertmacro REVOColorRef $REVOBgRef ${REVO_DARK_BG}
    !insertmacro REVOColorRef $REVOAccentRef ${REVO_DARK_ACCENT}
    !insertmacro REVOColorRef $REVOOnAccentRef ${REVO_DARK_ON_ACCENT}
    !insertmacro REVOColorRef $REVOTrackRef ${REVO_DARK_TRACK}
    !insertmacro REVOColorRef $REVOInk3Ref ${REVO_DARK_INK3}
    !insertmacro REVOColorRef $REVOHoverRef 67CCFF
    !insertmacro REVOColorRef $REVOPressedRef 3AA5DB
  ${Else}
    StrCpy $REVODark 0
    !insertmacro REVOColorRef $REVOBgRef ${REVO_LIGHT_BG}
    !insertmacro REVOColorRef $REVOAccentRef ${REVO_LIGHT_ACCENT}
    !insertmacro REVOColorRef $REVOOnAccentRef ${REVO_LIGHT_ON_ACCENT}
    !insertmacro REVOColorRef $REVOTrackRef ${REVO_LIGHT_TRACK}
    !insertmacro REVOColorRef $REVOInk3Ref ${REVO_LIGHT_INK3}
    !insertmacro REVOColorRef $REVOHoverRef 005BAA
    !insertmacro REVOColorRef $REVOPressedRef 005094
  ${EndIf}

  ; GDI+ draws the buttons (anti-aliased corners).
  System::Call '*(i 1, p 0, i 0, i 0) p .r1'
  System::Call 'gdiplus::GdiplusStartup(*p .r0, p r1, p 0)'
  System::Free $1

  !insertmacro REVOFont $REVOFontHero 30 600
  !insertmacro REVOFont $REVOFontTitle 24 600
  !insertmacro REVOFont $REVOFontBody 14 400
  !insertmacro REVOFont $REVOFontSmall 12 400
  !insertmacro REVOFont $REVOFontButton 14 600
FunctionEnd

; Called once the main window exists: the wizard's header, separators,
; branding and buttons go, and the page area takes the whole window.
Function ${UN}REVOGuiInit
  Call ${UN}REVOLoadTheme
  !insertmacro REVOPaint $HWNDPARENT page

  ; Windows 11: a title bar in the page color, dark with the dark theme.
  System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 20, *i $REVODark, i 4)'
  System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 35, *i $REVOBgRef, i 4)'

  ; Branding (1028, 1256), header (1034, 1037–1039) and separators (1035, 1036).
  ${ForEach} $1 1028 1039 + 1
    GetDlgItem $0 $HWNDPARENT $1
    ${If} $0 <> 0
      ShowWindow $0 ${SW_HIDE}
    ${EndIf}
  ${Next}
  GetDlgItem $0 $HWNDPARENT 1256
  ShowWindow $0 ${SW_HIDE}
  Call ${UN}REVOHideButtons

  ; One window size in every language (NSIS sizes the dialog by the language's
  ; font), kept centered where NSIS put it.
  System::Call '*(i, i, i, i) p .r1'
  System::Call 'user32::GetWindowRect(p $HWNDPARENT, p r1)'
  System::Call '*$1(i .r4, i .r5, i .r6, i .r7)'
  System::Call 'user32::GetClientRect(p $HWNDPARENT, p r1)'
  System::Call '*$1(i, i, i .r2, i .r3)'
  System::Free $1
  IntOp $6 $6 - $4 ; window size
  IntOp $7 $7 - $5
  ${REVOScale} $8 500 ; new client size
  ${REVOScale} $9 360
  IntOp $0 $6 - $2 ; plus the frame
  IntOp $0 $0 + $8
  IntOp $1 $7 - $3
  IntOp $1 $1 + $9
  IntOp $2 $6 - $0 ; recentered
  IntOp $2 $2 / 2
  IntOp $4 $4 + $2
  IntOp $3 $7 - $1
  IntOp $3 $3 / 2
  IntOp $5 $5 + $3
  System::Call 'user32::SetWindowPos(p $HWNDPARENT, p 0, i r4, i r5, i r0, i r1, i 0x14)'
  System::Call '*(i, i, i, i) p .r1'
  System::Call 'user32::GetClientRect(p $HWNDPARENT, p r1)'
  System::Call '*$1(i, i, i .r2, i .r3)'
  System::Free $1
  GetDlgItem $0 $HWNDPARENT 1018
  System::Call 'user32::SetWindowPos(p r0, p 0, i 0, i 0, i r2, i r3, i 0x14)'
  StrCpy $REVOClientWidth $2
  StrCpy $REVOClientHeight $3
  IntOp $REVOWidth $2 * 96
  IntOp $REVOWidth $REVOWidth / $REVODpi
  IntOp $REVOHeight $3 * 96
  IntOp $REVOHeight $REVOHeight / $REVODpi
  IntOp $REVOInner $REVOWidth - 48
FunctionEnd

; The Back, Next and Cancel buttons (3, 1, 2), which NSIS shows again on every
; page. Next stays the default button, so Enter still moves on.
Function ${UN}REVOHideButtons
  ${ForEach} $1 1 3 + 1
    GetDlgItem $0 $HWNDPARENT $1
    ShowWindow $0 ${SW_HIDE}
  ${Next}
FunctionEnd

; Native buttons handle input. Poll only their visual state, redrawing once
; per change. Release the timer and bitmap when the page closes.
Function ${UN}REVOButtonFeedback
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  System::Call 'user32::IsWindowEnabled(p $REVOMainButton) i .r0'
  ${If} $0 <> 0
    StrCpy $0 1
    SendMessage $REVOMainButton ${BM_GETSTATE} 0 0 $1
    IntOp $2 $1 & 8 ; BST_FOCUS
    ${If} $2 <> 0
      IntOp $0 $0 | 2
    ${EndIf}
    IntOp $2 $1 & 4 ; BST_PUSHED
    ${If} $2 <> 0
      IntOp $0 $0 | 8
    ${EndIf}
    System::Call '*(i, i) p .r1'
    System::Call 'user32::GetCursorPos(p r1)'
    System::Call '*$1(l .r2)'
    System::Call 'user32::WindowFromPoint(l r2) p .r3'
    System::Free $1
    ${If} $3 = $REVOMainButton
      IntOp $0 $0 | 4
    ${EndIf}
  ${EndIf}
  ${If} $0 <> $REVOButtonState
    StrCpy $REVOButtonState $0
    System::Call 'user32::GetWindowTextW(p $REVOMainButton, w .r1, i ${NSIS_MAX_STRLEN})'
    Push $REVOMainButton
    Push $1
    Push $0
    Call ${UN}REVODrawButton
  ${EndIf}
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

Function ${UN}REVOReleaseButton
  ${NSD_KillTimer} ${UN}REVOButtonFeedback
  System::Call 'gdi32::DeleteObject(p $REVOButtonBitmap)'
  StrCpy $REVOButtonBitmap 0
  StrCpy $REVOMainButton 0
FunctionEnd

; Draws the button bitmap for the native control on the stack (see REVOButton).
Function ${UN}REVODrawButton
  Pop $R9 ; visual state: enabled, focused, hovered, pressed
  Pop $R8 ; text
  Pop $R7 ; control
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  Push $7
  Push $8
  Push $9
  IntOp $0 $R9 & 1
  ${If} $0 <> 0
    StrCpy $8 $REVOAccentRef
    StrCpy $9 $REVOOnAccentRef
    IntOp $0 $R9 & 4
    ${If} $0 <> 0
      StrCpy $8 $REVOHoverRef
    ${EndIf}
    IntOp $0 $R9 & 8
    ${If} $0 <> 0
      StrCpy $8 $REVOPressedRef
    ${EndIf}
  ${Else}
    StrCpy $8 $REVOTrackRef
    StrCpy $9 $REVOInk3Ref
  ${EndIf}

  System::Call '*(i, i, i, i) p .r6'
  System::Call 'user32::GetClientRect(p R7, p r6)'
  System::Call '*$6(i, i, i .r4, i .r5)'
  System::Call 'user32::GetDC(p 0) p .r0'
  System::Call 'gdi32::CreateCompatibleDC(p r0) p .r1'
  System::Call 'user32::ReleaseDC(p 0, p r0)'
  ; A top-down 24-bit bitmap: in a 32-bit one GDI's text would leave alpha 0,
  ; and the static control would blend those pixels away.
  IntOp $7 0 - $5
  System::Call '*(i 40, i r4, i r7, &i2 1, &i2 24, i 0, i 0, i 0, i 0, i 0, i 0, i 0) p .r0'
  System::Call 'gdi32::CreateDIBSection(p r1, p r0, i 0, *p .r7, p 0, i 0) p .r2'
  System::Free $0
  System::Call 'gdi32::SelectObject(p r1, p r2) p .r3'

  ; The page color around the corners.
  System::Call 'gdi32::CreateSolidBrush(i $REVOBgRef) p .r0'
  System::Call 'user32::FillRect(p r1, p r6, p r0)'
  System::Call 'gdi32::DeleteObject(p r0)'

  ; The rounded rectangle, in GDI+'s ARGB: two rectangles and four circles
  ; (System::Call cannot pass the REAL angles of a path's arcs).
  IntOp $0 $8 & 0xFF
  IntOp $0 $0 << 16
  IntOp $7 $8 & 0xFF00
  IntOp $0 $0 | $7
  IntOp $7 $8 >> 16
  IntOp $7 $7 & 0xFF
  IntOp $0 $0 | $7
  IntOp $8 $0 | 0xFF000000
  System::Call 'gdiplus::GdipCreateFromHDC(p r1, *p .r0)'
  System::Call 'gdiplus::GdipSetSmoothingMode(p r0, i 4)'
  System::Call 'gdiplus::GdipCreateSolidFill(i r8, *p .r8)'
  ${REVOScale} $R6 6 ; corner radius
  IntOp $R3 $R6 * 2
  IntOp $R4 $4 - $R3
  IntOp $R5 $5 - $R3
  System::Call 'gdiplus::GdipFillRectangleI(p r0, p r8, i R6, i 0, i R4, i r5)'
  System::Call 'gdiplus::GdipFillRectangleI(p r0, p r8, i 0, i R6, i r4, i R5)'
  System::Call 'gdiplus::GdipFillEllipseI(p r0, p r8, i 0, i 0, i R3, i R3)'
  System::Call 'gdiplus::GdipFillEllipseI(p r0, p r8, i R4, i 0, i R3, i R3)'
  System::Call 'gdiplus::GdipFillEllipseI(p r0, p r8, i 0, i R5, i R3, i R3)'
  System::Call 'gdiplus::GdipFillEllipseI(p r0, p r8, i R4, i R5, i R3, i R3)'
  System::Call 'gdiplus::GdipDeleteBrush(p r8)'
  System::Call 'gdiplus::GdipDeleteGraphics(p r0)'

  ; The label.
  System::Call 'gdi32::SelectObject(p r1, p $REVOFontButton)'
  System::Call 'gdi32::SetBkMode(p r1, i 1)'
  System::Call 'gdi32::SetTextColor(p r1, i r9)'
  System::Call 'user32::DrawTextW(p r1, w R8, i -1, p r6, i 0x25)' ; DT_CENTER | DT_VCENTER | DT_SINGLELINE

  IntOp $0 $R9 & 2
  ${If} $0 <> 0
    ${REVOScale} $0 4
    IntOp $4 $4 - $0
    IntOp $5 $5 - $0
    System::Call '*$6(i r0, i r0, i r4, i r5)'
    System::Call 'user32::DrawFocusRect(p r1, p r6)'
  ${EndIf}

  System::Call 'gdi32::SelectObject(p r1, p r3)'
  System::Call 'gdi32::DeleteDC(p r1)'
  System::Free $6
  SendMessage $R7 ${BM_SETIMAGE} 0 $2 $0
  StrCpy $REVOButtonBitmap $2
  ${If} $0 <> 0
    System::Call 'gdi32::DeleteObject(p r0)'
  ${EndIf}
  Pop $9
  Pop $8
  Pop $7
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

; Click handlers: on to the next page (past the last one, the window closes),
; and the check box's label.
Function ${UN}REVONext
  Pop $0
  SendMessage $HWNDPARENT 0x408 1 0
FunctionEnd

Function ${UN}REVOToggleCheck
  Pop $0
  SendMessage $REVOCheckBox ${BM_GETCHECK} 0 0 $0
  ${If} $0 = ${BST_CHECKED}
    SendMessage $REVOCheckBox ${BM_SETCHECK} ${BST_UNCHECKED} 0
  ${Else}
    SendMessage $REVOCheckBox ${BM_SETCHECK} ${BST_CHECKED} 0
  ${EndIf}
FunctionEnd

; Restyles the built-in progress page, with the title on the stack.
Function ${UN}REVOStyleProgress
  Pop $6
  Call ${UN}REVOHideButtons
  FindWindow $5 "#32770" "" $HWNDPARENT
  !insertmacro REVOPaint $5 page
  ; NSIS keeps a built-in page at its template size; this one takes the window.
  System::Call 'user32::SetWindowPos(p r5, p 0, i 0, i 0, i $REVOClientWidth, i $REVOClientHeight, i 0x16)'

  ; The details list and its button stay out of sight.
  GetDlgItem $0 $5 1016
  ShowWindow $0 ${SW_HIDE}
  GetDlgItem $0 $5 1027
  ShowWindow $0 ${SW_HIDE}

  !insertmacro REVOLogo $1 $5 70 64
  !insertmacro REVOText $1 $5 146 36 "$6" $REVOFontTitle ink

  ; A thin, flat bar in the accent color.
  GetDlgItem $0 $5 1004
  System::Call 'uxtheme::SetWindowTheme(p r0, w "", w "")'
  System::Call 'user32::GetWindowLongW(p r0, i ${GWL_STYLE}) i .r1'
  IntOp $1 $1 | ${PBS_SMOOTH}
  System::Call 'user32::SetWindowLongW(p r0, i ${GWL_STYLE}, i r1)'
  System::Call 'user32::SetWindowLongW(p r0, i ${GWL_EXSTYLE}, i 0)'
  SendMessage $0 ${PBM_SETBARCOLOR} 0 $REVOAccentRef
  SendMessage $0 ${PBM_SETBKCOLOR} 0 $REVOTrackRef
  IntOp $1 $REVOWidth * 15
  IntOp $1 $1 / 100
  IntOp $2 $REVOWidth * 70
  IntOp $2 $2 / 100
  ${REVOScale} $1 $1
  ${REVOScale} $2 $2
  ${REVOScale} $3 200
  ${REVOScale} $4 4
  System::Call 'user32::SetWindowPos(p r0, p 0, i r1, i r3, i r2, i r4, i 0x34)'

  ; What it is doing, under the bar.
  GetDlgItem $0 $5 1006
  SendMessage $0 ${WM_SETFONT} $REVOFontSmall 1
  !insertmacro REVOPaint $0 ink3
  System::Call 'user32::GetWindowLongW(p r0, i ${GWL_STYLE}) i .r1'
  ; The low five bits are the static's type (here SS_LEFTNOWORDWRAP); OR-ing
  ; SS_CENTER into it would make it owner-drawn.
  IntOp $1 $1 & 0xFFFFFFE0
  IntOp $1 $1 | ${SS_CENTER}
  IntOp $1 $1 | ${SS_PATHELLIPSIS}
  System::Call 'user32::SetWindowLongW(p r0, i ${GWL_STYLE}, i r1)'
  ${REVOScale} $1 24
  ${REVOScale} $2 $REVOInner
  ${REVOScale} $3 216
  ${REVOScale} $4 20
  System::Call 'user32::SetWindowPos(p r0, p 0, i r1, i r3, i r2, i r4, i 0x34)'
FunctionEnd

!macroend
!insertmacro REVOSharedFunctions ""
!insertmacro REVOSharedFunctions "un."

; ---- Installer: install or upgrade ------------------------------------------------

Var REVOOldVersion
Var REVOCompare ; 2: not installed; 1: upgrade; 0: same version; -1: newer installed
Var REVOLocationText
Var REVOInfoIcon ; after the location outside Program Files (REVOPlaceNote)
Var REVOInfoFont
Var REVOTip

Function REVODetect
  StrCpy $REVOCompare 2
  ReadRegStr $REVOOldVersion SHCTX "${UNINSTKEY}" "DisplayVersion"
  ReadRegStr $0 SHCTX "${UNINSTKEY}" "UninstallString"
  ${If} $0 != ""
    ${If} $REVOOldVersion == ""
      StrCpy $REVOCompare 1
    ${Else}
      ExecWait '"$PLUGINSDIR\revo-version.exe" --revo-compare-version "$REVOOldVersion"' $REVOCompare
      ${If} $REVOCompare = 2
        StrCpy $REVOCompare -1
      ${EndIf}
    ${EndIf}
  ${EndIf}
FunctionEnd

Function REVOPageMain
  Call REVODetect
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}

  nsDialogs::Create 1018
  Pop $0
  !insertmacro REVOPaint $0 page

  !insertmacro REVOLogo $1 dialog 34 64
  !insertmacro REVOText $1 dialog 108 44 "${PRODUCTNAME}" $REVOFontHero ink
  !insertmacro REVOText $1 dialog 154 44 "$(REVOTagline)" $REVOFontBody ink2

  ${If} $REVOCompare = 1
    StrCpy $6 "$(REVOUpgradeFrom)"
    StrCpy $7 "$(REVOUpgrade)"
  ${ElseIf} $REVOCompare = 0
    StrCpy $6 "$(REVOSameVersion)"
    StrCpy $7 "$(REVOReinstall)"
  ${ElseIf} $REVOCompare = -1
    StrCpy $6 "$(REVONewerInstalled)"
    StrCpy $7 "$(REVOInstall)"
  ${Else}
    StrCpy $6 "$(REVOVersion)"
    StrCpy $7 "$(REVOInstall)"
  ${EndIf}
  !insertmacro REVOText $1 dialog 204 36 "$6" $REVOFontSmall ink3

  ${If} $REVOCompare = -1
    StrCpy $2 0
  ${Else}
    StrCpy $2 1
  ${EndIf}
  !insertmacro REVOButton $1 250 176 "$7" $2
  ${If} $2 = 1
    ${NSD_OnClick} $1 REVONext
  ${EndIf}

  ; Bottom line: where it goes and, for a new install, a way to change it.
  IntOp $2 $REVOHeight - 40
  IntOp $3 $REVOWidth - 120
  ; The line holds a path: in a right-to-left language it reads right to
  ; left (WS_EX_RTLREADING), or the path and the words around it swap.
  StrCpy $4 0
  ${If} "$(^RTL)" == "1"
    StrCpy $4 0x00002000
  ${EndIf}
  !insertmacro REVOControl $REVOLocationText dialog STATIC ${REVO_PATH} $4 24 $2 $3 20 "$(REVOLocation)" $REVOFontSmall
  !insertmacro REVOPaint $REVOLocationText ink3
  ${If} $REVOCompare = 2
    IntOp $3 $REVOWidth - 88
    !insertmacro REVOControl $1 dialog LINK ${__NSD_Link_STYLE} 0 $3 $2 64 20 "$(REVOChange)" $REVOFontSmall
    !insertmacro REVOPaint $1 link
    ${NSD_OnClick} $1 REVOChangeLocation
  ${EndIf}
  ; After the location, for a folder outside Program Files: an info glyph
  ; (Segoe MDL2 Assets, in Windows 10 and 11) whose tooltip says what stays
  ; in Program Files. REVOPlaceNote shows or hides it.
  ${REVOScale} $R0 12
  IntOp $R0 0 - $R0
  System::Call 'gdi32::CreateFontW(i R0, i 0, i 0, i 0, i 400, i 0, i 0, i 0, i 1, i 0, i 0, i 5, i 0, w "Segoe MDL2 Assets") p .s'
  Pop $REVOInfoFont
  IntOp $3 $2 + 3
  !insertmacro REVOControl $REVOInfoIcon dialog STATIC ${REVO_LABEL} 0 24 $3 16 16 "${U+E946}" $REVOInfoFont
  !insertmacro REVOPaint $REVOInfoIcon ink3
  Call REVOCreateTip
  Call REVOPlaceNote

  Call REVOHideButtons
  nsDialogs::Show
  Call REVOReleaseButton
FunctionEnd

; A tooltip over the info glyph and the location line, wrapped to most of the
; page's width, dark with the dark theme. TTF_IDISHWND | TTF_SUBCLASS: the
; controls (SS_NOTIFY) are the tools and pass the tooltip their mouse input.
Function REVOCreateTip
  ; WS_EX_TOPMOST; WS_POPUP | TTS_NOPREFIX | TTS_ALWAYSTIP; CW_USEDEFAULT.
  System::Call 'user32::CreateWindowExW(i 0x8, w "tooltips_class32", p 0, i 0x80000003, i 0x80000000, i 0x80000000, i 0x80000000, i 0x80000000, p $HWNDPARENT, p 0, p 0, p 0) p .s'
  Pop $REVOTip
  ${If} $REVODark = 1
    System::Call 'uxtheme::SetWindowTheme(p $REVOTip, w "DarkMode_Explorer", p 0)'
  ${EndIf}
  ${REVOScale} $R0 360
  SendMessage $REVOTip 0x418 0 $R0 ; TTM_SETMAXTIPWIDTH
  SendMessage $REVOTip 0x403 2 30000 ; TTM_SETDELAYTIME, TTDT_AUTOPOP
  StrCpy $R1 "$(REVOProgramFilesNote)"
  System::Call 'user32::GetParent(p $REVOInfoIcon) p .R2'
  ${ForEach} $R3 0 1 + 1
    ${If} $R3 = 0
      StrCpy $R4 $REVOInfoIcon
    ${Else}
      StrCpy $R4 $REVOLocationText
    ${EndIf}
    ; TOOLINFOW: cbSize, uFlags, hwnd, uId, rect, hinst, lpszText, lParam, lpReserved.
    System::Call '*(&l4, i 0x11, p R2, p R4, i 0, i 0, i 0, i 0, p 0, w R1, p 0, p 0) p .R5'
    SendMessage $REVOTip 0x432 0 $R5 ; TTM_ADDTOOLW
    System::Free $R5
  ${Next}
FunctionEnd

; The components that run as administrator or SYSTEM (the privileged service,
; administrator startup and the sensor driver) are copied to Program Files
; whatever the install folder: elsewhere a standard user could replace them.
; For a folder outside it, the info glyph follows the location's text, which
; is shortened (with an ellipsis) to leave it room, and the tooltip is on.
Function REVOPlaceNote
  StrCpy $0 "$PROGRAMFILES64\"
  StrLen $1 $0
  StrCpy $1 "$INSTDIR\" $1
  IntOp $3 $REVOWidth - 120 ; the location line's width
  ${If} $1 == $0 ; StrCmp ignores case, as paths do
    ShowWindow $REVOInfoIcon ${SW_HIDE}
    SendMessage $REVOTip 0x401 0 0 ; TTM_ACTIVATE
  ${Else}
    IntOp $3 $3 - 22
    StrCpy $R5 "$(REVOLocation)"
    !insertmacro REVOTextWidth $4 "$R5" $REVOFontSmall
    IntOp $4 $4 + 2
    ${IfThen} $4 > $3 ${|} StrCpy $4 $3 ${|}
    IntOp $4 $4 + 28 ; the left margin and a gap
    IntOp $5 $REVOHeight - 37
    ${REVOScale} $4 $4
    ${REVOScale} $5 $5
    System::Call 'user32::SetWindowPos(p $REVOInfoIcon, p 0, i r4, i r5, i 0, i 0, i 0x15)'
    ShowWindow $REVOInfoIcon ${SW_SHOW}
    SendMessage $REVOTip 0x401 1 0
  ${EndIf}
  ${REVOScale} $3 $3
  ${REVOScale} $4 20
  System::Call 'user32::SetWindowPos(p $REVOLocationText, p 0, i 0, i 0, i r3, i r4, i 0x16)'
FunctionEnd

Function REVOPageMainLeave
  ; A newer version blocks the button; Enter must not get past it either.
  ${IfThen} $REVOCompare = -1 ${|} Abort ${|}
  ; A new installation: when the folder cannot be kept to administrators
  ; at the selected location, the helper says why and asks; 1223 stays here
  ; to change the location. A helper that does not run holds nothing up.
  ${If} $REVOCompare = 2
    ExecWait '"$PLUGINSDIR\revo-version.exe" --revo-installer-folder "$INSTDIR" $HWNDPARENT $LANGUAGE' $0
    ${IfThen} $0 = 1223 ${|} Abort ${|}
  ${EndIf}
FunctionEnd

Function REVOChangeLocation
  Pop $0
  nsDialogs::SelectFolderDialog "$(REVOChooseFolder)" $INSTDIR
  Pop $0
  ${If} $0 != error
  ${AndIf} $0 != ""
    ; Like the directory page: a chosen parent folder gets a folder of its own.
    ; A drive root comes back with its backslash ("D:\").
    StrCpy $1 $0 1 -1
    ${If} $1 == "\"
      StrCpy $0 $0 -1
    ${EndIf}
    StrLen $1 "${PRODUCTNAME}"
    IntOp $1 0 - $1
    StrCpy $2 $0 "" $1
    ${If} $2 != "${PRODUCTNAME}"
      StrCpy $0 "$0\${PRODUCTNAME}"
    ${EndIf}
    StrCpy $INSTDIR $0
    SendMessage $REVOLocationText ${WM_SETTEXT} 0 "STR:$(REVOLocation)"
    Call REVOPlaceNote
  ${EndIf}
FunctionEnd

Function REVOPageProgress
  ${If} $UpdateMode = 1
  ${OrIf} $REVOCompare = 1
    Push "$(REVOUpdating)"
  ${Else}
    Push "$(REVOInstalling)"
  ${EndIf}
  Call REVOStyleProgress
FunctionEnd

; ---- Installer: finish ---------------------------------------------------------

Var REVOLaunchApp

Function REVOPageFinish
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}

  nsDialogs::Create 1018
  Pop $0
  !insertmacro REVOPaint $0 page
  StrCpy $REVOLaunchApp 1

  !insertmacro REVOLogo $1 dialog 34 64
  !insertmacro REVOText $1 dialog 110 36 "$(REVOInstalled)" $REVOFontTitle ink
  !insertmacro REVOText $1 dialog 150 22 "$(REVOInstalledText)" $REVOFontBody ink2
  ${If} $UpdateMode = 1
    StrCpy $2 0
  ${Else}
    StrCpy $2 1
  ${EndIf}
  !insertmacro REVOCheck $1 185 "$(REVODesktopShortcut)" $2
  !insertmacro REVOButton $1 228 176 "$(REVOLaunch)" 1
  ${NSD_OnClick} $1 REVONext
  !insertmacro REVOLink $1 280 "$(REVOClose)"
  ${NSD_OnClick} $1 REVOCloseOnly

  Call REVOHideButtons
  nsDialogs::Show
  Call REVOReleaseButton
FunctionEnd

Function REVOCloseOnly
  Pop $0
  StrCpy $REVOLaunchApp 0
  SendMessage $HWNDPARENT 0x408 1 0
FunctionEnd

Function REVOPageFinishLeave
  SendMessage $REVOCheckBox ${BM_GETCHECK} 0 0 $0
  ${If} $0 = ${BST_CHECKED}
    Call CreateOrUpdateDesktopShortcut
  ${EndIf}
  ${If} $REVOLaunchApp = 1
    Call RunMainBinary
  ${EndIf}
FunctionEnd

; ---- Uninstaller ----------------------------------------------------------------

Function un.REVOPageConfirm
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}

  nsDialogs::Create 1018
  Pop $0
  !insertmacro REVOPaint $0 page

  !insertmacro REVOLogo $1 dialog 34 64
  !insertmacro REVOText $1 dialog 110 36 "$(REVOUninstallTitle)" $REVOFontTitle ink
  !insertmacro REVOText $1 dialog 150 22 "$(REVOUninstallText)" $REVOFontBody ink2
  !insertmacro REVOCheck $1 185 "$(REVODeleteData)" 0
  !insertmacro REVOButton $1 228 176 "$(REVOUninstall)" 1
  ${NSD_OnClick} $1 un.REVONext
  !insertmacro REVOLink $1 280 "$(REVOCancel)"
  ${NSD_OnClick} $1 un.REVOQuit

  Call un.REVOHideButtons
  nsDialogs::Show
  Call un.REVOReleaseButton
FunctionEnd

Function un.REVOPageConfirmLeave
  ; Read by the Uninstall section.
  SendMessage $REVOCheckBox ${BM_GETCHECK} 0 0 $DeleteAppDataCheckboxState
  ; Straight on to the done page once the files are gone.
  SetAutoClose true
FunctionEnd

Function un.REVOQuit
  Pop $0
  Quit
FunctionEnd

Function un.REVOPageProgress
  Push "$(REVOUninstalling)"
  Call un.REVOStyleProgress
FunctionEnd

Function un.REVOPageDone
  ${If} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    Abort
  ${EndIf}

  nsDialogs::Create 1018
  Pop $0
  !insertmacro REVOPaint $0 page

  !insertmacro REVOLogo $1 dialog 34 64
  !insertmacro REVOText $1 dialog 110 36 "$(REVOUninstalled)" $REVOFontTitle ink
  !insertmacro REVOText $1 dialog 150 22 "$(REVOUninstalledText)" $REVOFontBody ink2
  ; Kernel sensors install PawnIO, a driver other hardware monitors share:
  ; the uninstall removes only its setup leftovers (installer-hooks.nsh), so
  ; say that the driver stays and where to remove it. Up to three lines; the
  ; button moves down to make room.
  ClearErrors
  ReadRegStr $2 HKLM "SYSTEM\CurrentControlSet\Services\PawnIO" "ImagePath"
  ${If} ${Errors}
    !insertmacro REVOButton $1 228 176 "$(REVOClose)" 1
  ${Else}
    !insertmacro REVOText $1 dialog 180 52 "$(REVOPawnIOKept)" $REVOFontSmall ink3
    !insertmacro REVOButton $1 248 176 "$(REVOClose)" 1
  ${EndIf}
  ${NSD_OnClick} $1 un.REVONext

  Call un.REVOHideButtons
  nsDialogs::Show
  Call un.REVOReleaseButton
FunctionEnd
