use super::*;
pub(super) unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_DESTROY {
        STATE.with(|slot| {
            if let Ok(mut slot) = slot.try_borrow_mut()
                && let Some(state) = slot.as_mut()
            {
                state.accessibility.clear();
            }
        });
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    if message == WM_NCDESTROY {
        STATE.with(|state| {
            if let Ok(mut state) = state.try_borrow_mut() {
                state.take();
            }
        });
    }
    // Handle WM_CTLCOLOR* messages — they need to return HBRUSH as LRESULT
    if message == WM_ERASEBKGND
        && let Some(background_brush) =
            CONTROL_PAINT.with(|paint| paint.get().map(|colors| colors.background_brush))
    {
        unsafe {
            let mut rect: RECT = std::mem::zeroed();
            GetClientRect(window, &mut rect);
            FillRect(wparam as HDC, &rect, background_brush);
        }
        return 1;
    }
    if matches!(
        message,
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORDLG
    ) {
        let colors = CONTROL_PAINT.with(|paint| {
            paint
                .get()
                .map(|colors| colors.colors(message, lparam as HWND))
        });
        if let Some((brush, text, background, mode)) = colors
            && !brush.is_null()
        {
            unsafe {
                SetTextColor(wparam as HDC, text);
                SetBkColor(wparam as HDC, background);
                SetBkMode(wparam as HDC, mode);
            }
            return brush as LRESULT;
        }
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    }
    let mut needs_repaint = matches!(
        message,
        WM_SIZE | WM_DPICHANGED | WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE
    );
    let repaint_all_children = needs_repaint && message != WM_SIZE;
    let mut repaint_primary_action = false;
    let handled = STATE.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return false;
        };
        let Some(state) = slot.as_mut() else {
            return false;
        };
        match message {
            WM_DRAWITEM => {
                if lparam != 0 {
                    let item = unsafe { &*(lparam as *const DRAWITEMSTRUCT) };
                    return state.draw_primary_action(item);
                }
                false
            }
            WM_SIZE => {
                state.layout_batched();
                true
            }
            WM_GETMINMAXINFO => {
                if lparam != 0 {
                    unsafe {
                        let mut window_rect: RECT = std::mem::zeroed();
                        let mut client_rect: RECT = std::mem::zeroed();
                        GetWindowRect(window, &mut window_rect);
                        GetClientRect(window, &mut client_rect);
                        let frame_width = ((window_rect.right - window_rect.left)
                            - (client_rect.right - client_rect.left))
                            .max(0);
                        let frame_height = ((window_rect.bottom - window_rect.top)
                            - (client_rect.bottom - client_rect.top))
                            .max(0);
                        let info = &mut *(lparam as *mut MINMAXINFO);
                        info.ptMinTrackSize = POINT {
                            x: scaled(800, state.dpi) + frame_width,
                            y: scaled(470, state.dpi) + frame_height,
                        };
                    }
                }
                true
            }

            WM_COMMAND=>{
                let id=wparam&0xffff;let event=(wparam>>16) as u32;
                if state.is_running&&id!=CANCEL{return true;}
                if id==CANCEL {
                    if state.is_running{state.stop.store(true,Ordering::Relaxed);enable(state.cancel_btn,false);set_text(state.status_label,"Stop requested. Waiting for the current file and verification to finish.");}
                }else if id==CLOSE{unsafe{PostMessageW(window,WM_CLOSE,0,0);}}
                else if id==ACTION&&event==CBN_SELCHANGE{
                    state.refresh();
                    state.invalidate();
                    let preview=state.selected_read_only_operation();
                    state.run_operation(preview, state.action);
                    needs_repaint=true;
                    repaint_primary_action=true;
                }
                else if event==BN_CLICKED{
                    needs_repaint=true;
                    match id{
                        PREVIEW|CHECK=>{let operation=state.selected_read_only_operation();state.run_operation(operation,state.preview)},APPLY=>state.run_operation(Operation::Apply, state.preview),DRY=>state.run_operation(Operation::DryRun, state.preview),
                        PREVIOUS_PAGE=>state.change_copy_page(false),NEXT_PAGE=>state.change_copy_page(true),
                        MUSIC|ADVANCED|VERIFIED|KEEP|DESKTOP_SHORTCUT=>{
                            state.refresh();
                            state.invalidate();
                            if matches!(id, MUSIC | VERIFIED | KEEP) {
                                let operation=state.selected_read_only_operation();
                                state.run_operation(operation,state.action);
                            }
                            needs_repaint=true;
                        },
                        TECHNICAL=>state.render(),
                        BROWSE_ROOT|BROWSE_BACKUP|SAVE=>state.browse(id),
                        300..=315=>{if checked(state.advanced){state.browse(id);}},
                        RECOVERY=>{if let Some(local)=std::env::var_os("LOCALAPPDATA"){state.open_location(PathBuf::from(local).join("ICloudFolderSettler/Recovery").as_os_str());}},
                        HELP=>{if let Some(root)=SOURCE.get(){state.open_location(root.join("README.md").as_os_str());}},
                        INSTALL=>{
                            if let Ok(mut options)=state.snapshot(){options.action="Install for me".into();options.folder_paths.clear();
                                match confirm(state.window,&options){Ok(true)=>state.start(options,"Apply",0,state.preview),Ok(false)=>{},Err(e)=>set_text(state.status_label,&e)}
                            }
                        }
                        _=>{}
                    }
                }else if (id==ROOT||id==BACKUP||(200..216).contains(&id))&&event==EN_CHANGE{
                    if id==ROOT{state.refresh();}state.invalidate();
                }
                true
            }
            WM_APP_VISUAL_QA_FLASH => {
                let allowed = std::env::var("ICLOUD_VISUAL_QA_TEST_MODE").as_deref() == Ok("1")
                    && std::env::var_os("ICLOUD_TEST_DESKTOP").is_some();
                if allowed {
                    VISUAL_QA_FLASH_ACTIVE.with(|active| active.set(true));
                    let timer = unsafe {
                        SetTimer(window, VISUAL_QA_FLASH_TIMER, 700, None)
                    };
                    if timer == 0 {
                        VISUAL_QA_FLASH_ACTIVE.with(|active| active.set(false));
                        false
                    } else {
                        repaint_primary_action = true;
                        true
                    }
                } else {
                    false
                }
            }
            WM_TIMER if wparam == VISUAL_QA_FLASH_TIMER => {
                VISUAL_QA_FLASH_ACTIVE.with(|active| active.set(false));
                unsafe { KillTimer(window, VISUAL_QA_FLASH_TIMER) };
                repaint_primary_action = true;
                true
            }
            WM_TIMER => {
                let was_running = state.is_running;
                state.poll();
                needs_repaint |= was_running && !state.is_running;
                true
            }
            WM_CLOSE => state.is_running,
            WM_DPICHANGED => {
                state.dpi = state
                    .fixture_dpi
                    .unwrap_or((wparam & 0xffff) as u32)
                    .max(96);
                state.rounded_sizes.clear();
                if let Err(error) = state.fonts() {
                    set_text(state.status, &error);
                }
                if lparam != 0 {
                    unsafe {
                        let rect = &*(lparam as *const RECT);
                        SetWindowPos(
                            window,
                            null_mut(),
                            rect.left,
                            rect.top,
                            rect.right - rect.left,
                            rect.bottom - rect.top,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
                state.layout_batched();
                true
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE => {
                state.client_animations = client_area_animations_enabled();
                if state.is_running {
                    state.update_progress_mode();
                }
                if let Err(error) = state.fonts() {
                    set_text(state.status, &error);
                }
                if let Err(error) = state.refresh_theme() {
                    set_text(state.status, &error);
                }
                state.layout_batched();
                true
            }
            _ => false,
        }
    });
    if handled {
        if repaint_primary_action {
            // Refresh changes the owner-drawn Apply caption while STATE is
            // mutably borrowed. A synchronous WM_DRAWITEM can therefore be
            // skipped during SetWindowText; repaint the child after that borrow
            // ends so the updated caption is drawn reliably after mode changes.
            unsafe {
                let apply = GetDlgItem(window, APPLY as i32);
                if !apply.is_null() {
                    RedrawWindow(
                        apply,
                        null_mut(),
                        null_mut(),
                        RDW_INVALIDATE | RDW_UPDATENOW,
                    );
                }
            }
        }
        if needs_repaint {
            // Size and theme changes need a coordinated full repaint. Option
            // and operation changes update their own controls; repaint only
            // the parent surface so unrelated child controls do not flash.
            // Flush this small background repaint before returning: controls
            // such as the verified-folder checkbox move when Music is toggled,
            // and leaving the old parent pixels queued can show its old label
            // underneath the newly inserted Music row.
            let flags = if repaint_all_children {
                RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN
            } else {
                RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW
            };
            unsafe {
                RedrawWindow(window, null_mut(), null_mut(), flags);
            }
        }
        0
    } else {
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }
}
