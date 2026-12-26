use std::{
    cell::{Cell, RefCell},
    ptr::null_mut,
};

use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{
        CreateRoundRectRgn, DeleteObject, MapWindowPoints, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE,
        RDW_UPDATENOW, RedrawWindow, SetWindowRgn,
    },
    UI::WindowsAndMessaging::*,
};

thread_local! { static BATCH_LAYOUT_CHILD_REDRAW: Cell<bool> = const { Cell::new(false) }; }
thread_local! { static DEFERRED_LAYOUT_POSITIONS: RefCell<Option<Vec<DeferredWindowPosition>>> = const { RefCell::new(None) }; }

pub(crate) fn batch_layout_active() -> bool {
    BATCH_LAYOUT_CHILD_REDRAW.with(Cell::get)
}

#[derive(Clone, Copy)]
pub(crate) struct DeferredWindowPosition {
    window: HWND,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

pub(crate) fn scaled(value: i32, dpi: u32) -> i32 {
    (value * dpi as i32 + 48) / 96
}

pub(crate) fn place(window: HWND, x: i32, y: i32, width: i32, height: i32, dpi: u32) {
    let x = scaled(x, dpi);
    let y = scaled(y, dpi);
    let width = scaled(width.max(1), dpi);
    let height = scaled(height.max(1), dpi);
    unsafe {
        if window.is_null() {
            return;
        }
        let parent = GetParent(window);
        let mut current: RECT = std::mem::zeroed();
        if GetWindowRect(window, &mut current) != 0 {
            MapWindowPoints(
                null_mut(),
                parent,
                (&mut current as *mut RECT).cast::<POINT>(),
                2,
            );
            if current.left == x
                && current.top == y
                && current.right - current.left == width
                && current.bottom - current.top == height
            {
                return;
            }
        }
        if BATCH_LAYOUT_CHILD_REDRAW.with(Cell::get) {
            let queued = DEFERRED_LAYOUT_POSITIONS.with(|positions| {
                let Ok(mut positions) = positions.try_borrow_mut() else {
                    return false;
                };
                let Some(positions) = positions.as_mut() else {
                    return false;
                };
                positions.push(DeferredWindowPosition {
                    window,
                    x,
                    y,
                    width,
                    height,
                });
                true
            });
            if queued {
                return;
            }
        }
        MoveWindow(window, x, y, width, height, 0);
        // During resize/DPI/theme relayout, defer children to the coordinated
        // full repaint at the end of the window message. For an option change,
        // repaint only controls whose geometry actually changed.
        if !BATCH_LAYOUT_CHILD_REDRAW.with(Cell::get) {
            RedrawWindow(
                window,
                null_mut(),
                null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW,
            );
        }
    }
}

pub(crate) fn batch_layout(layout: impl FnOnce()) -> Vec<DeferredWindowPosition> {
    let previous_positions =
        DEFERRED_LAYOUT_POSITIONS.with(|positions| positions.replace(Some(Vec::with_capacity(96))));
    BATCH_LAYOUT_CHILD_REDRAW.with(|batch| {
        let previous = batch.replace(true);
        layout();
        batch.set(previous);
    });
    DEFERRED_LAYOUT_POSITIONS.with(|positions| {
        let pending = positions.replace(previous_positions);
        pending.unwrap_or_default()
    })
}

pub(crate) fn commit_deferred_layout_positions(positions: &[DeferredWindowPosition]) {
    if positions.is_empty() {
        return;
    }
    unsafe {
        let mut deferred = BeginDeferWindowPos(positions.len() as i32);
        let mut queue_complete = !deferred.is_null();
        if queue_complete {
            for position in positions {
                let next = DeferWindowPos(
                    deferred,
                    position.window,
                    null_mut(),
                    position.x,
                    position.y,
                    position.width,
                    position.height,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW,
                );
                if next.is_null() {
                    queue_complete = false;
                    break;
                }
                deferred = next;
            }
        }

        let applied = if queue_complete {
            EndDeferWindowPos(deferred) != 0
        } else {
            // A failed DeferWindowPos sequence must be abandoned without calling
            // EndDeferWindowPos. Reapply the complete target set synchronously;
            // the parent's final repaint runs after layout returns.
            false
        };
        if !applied {
            for position in positions {
                MoveWindow(
                    position.window,
                    position.x,
                    position.y,
                    position.width,
                    position.height,
                    0,
                );
            }
        }

        // SWP_NOREDRAW prevents intermediate child paints while the batch is
        // committed. Queue one redraw per changed child; the parent is invalidated
        // separately to clear newly exposed background without repainting every
        // unchanged child during every mouse-resize step.
        for position in positions {
            RedrawWindow(
                position.window,
                null_mut(),
                null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_FRAME,
            );
        }
    }
}

pub(crate) fn show_without_redraw(window: HWND, command: i32) {
    let show = command == SW_SHOW;
    let has_visible_style = unsafe { GetWindowLongW(window, GWL_STYLE) as u32 & WS_VISIBLE != 0 };
    if has_visible_style == show {
        return;
    }
    let visibility = if command == SW_SHOW {
        SWP_SHOWWINDOW
    } else {
        SWP_HIDEWINDOW
    };
    unsafe {
        SetWindowPos(
            window,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | visibility,
        );
        if show {
            // Only paint a child when it becomes visible. Repainting every child
            // after an option change makes the whole form visibly flash.
            RedrawWindow(
                window,
                null_mut(),
                null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW,
            );
        }
    }
}

pub(crate) fn set_control_corner_region(
    window: HWND,
    width: i32,
    height: i32,
    dpi: u32,
    rounded: bool,
) {
    unsafe {
        if !rounded {
            SetWindowRgn(window, null_mut(), 0);
            return;
        }
        if width <= 0 || height <= 0 {
            return;
        }
        let diameter = scaled(8, dpi).max(2);
        let region = CreateRoundRectRgn(0, 0, width, height, diameter, diameter);
        if !region.is_null() && SetWindowRgn(window, region, 0) == 0 {
            DeleteObject(region);
        }
    }
}
