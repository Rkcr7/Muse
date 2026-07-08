//! Raw touch input for takeover mode: 5-finger tap = quit, horizontal
//! one-finger swipe = flip pages (previous / next).

use std::io;
use std::os::fd::RawFd;

const EV_ABS: u16 = 3;
const ABS_MT_SLOT: u16 = 47;
const ABS_MT_POSITION_X: u16 = 53;
const ABS_MT_TRACKING_ID: u16 = 57;
const EVIOCGRAB: libc::c_ulong = 0x40044590;
const MAX_SLOTS: usize = 16;
/// Minimum horizontal travel (px) for a lift to count as a page swipe.
const SWIPE_MIN: i32 = 280;

/// What the touch surface reported this drain.
#[derive(Debug, PartialEq, Eq)]
pub enum Gesture {
    None,
    Quit,
    /// Swipe right → show the previous (older) page.
    PrevPage,
    /// Swipe left → show the next (newer) page.
    NextPage,
}

pub struct TouchDevice {
    fd: RawFd,
    slots: [bool; MAX_SLOTS],
    start_x: [i32; MAX_SLOTS],
    last_x: [i32; MAX_SLOTS],
    cur: usize,
}

impl TouchDevice {
    pub fn open() -> io::Result<Self> {
        for i in 0..8 {
            let name_path = format!("/sys/class/input/event{i}/device/name");
            if let Ok(name) = std::fs::read_to_string(&name_path) {
                if name.to_lowercase().contains("touch") {
                    let path = std::ffi::CString::new(format!("/dev/input/event{i}")).unwrap();
                    let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
                    if fd < 0 {
                        return Err(io::Error::last_os_error());
                    }
                    unsafe { libc::ioctl(fd, EVIOCGRAB, 1i32) };
                    return Ok(Self {
                        fd,
                        slots: [false; MAX_SLOTS],
                        start_x: [i32::MIN; MAX_SLOTS],
                        last_x: [i32::MIN; MAX_SLOTS],
                        cur: 0,
                    });
                }
            }
        }
        Err(io::Error::new(io::ErrorKind::NotFound, "no touch device"))
    }

    /// Drain touch events, returning a gesture. 5 fingers → Quit (wins);
    /// otherwise a one-finger horizontal lift over `SWIPE_MIN` → page flip.
    pub fn drain(&mut self) -> Gesture {
        let mut gesture = Gesture::None;
        let mut buf = [0u8; 24 * 64];
        loop {
            let n = unsafe { libc::read(self.fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
            if n <= 0 {
                break;
            }
            for chunk in buf[..n as usize].chunks_exact(24) {
                let etype = u16::from_le_bytes(chunk[16..18].try_into().unwrap());
                let code = u16::from_le_bytes(chunk[18..20].try_into().unwrap());
                let value = i32::from_le_bytes(chunk[20..24].try_into().unwrap());
                if etype != EV_ABS {
                    continue;
                }
                match code {
                    ABS_MT_SLOT => self.cur = (value.max(0) as usize).min(MAX_SLOTS - 1),
                    ABS_MT_POSITION_X => {
                        if self.start_x[self.cur] == i32::MIN {
                            self.start_x[self.cur] = value;
                        }
                        self.last_x[self.cur] = value;
                    }
                    ABS_MT_TRACKING_ID => {
                        let was = self.slots[self.cur];
                        let now = value != -1;
                        self.slots[self.cur] = now;
                        let fingers = self.slots.iter().filter(|&&s| s).count();
                        if now && !was {
                            self.start_x[self.cur] = i32::MIN; // set on first X
                            self.last_x[self.cur] = i32::MIN;
                        }
                        if !now && was {
                            // Finger lifted: a lone horizontal drag flips pages.
                            let (sx, lx) = (self.start_x[self.cur], self.last_x[self.cur]);
                            if fingers == 0 && sx != i32::MIN && lx != i32::MIN {
                                let dx = lx - sx;
                                if dx <= -SWIPE_MIN {
                                    gesture = Gesture::NextPage;
                                } else if dx >= SWIPE_MIN {
                                    gesture = Gesture::PrevPage;
                                }
                            }
                        }
                        if fingers >= 5 {
                            gesture = Gesture::Quit;
                        }
                    }
                    _ => {}
                }
            }
        }
        gesture
    }
}

impl Drop for TouchDevice {
    fn drop(&mut self) {
        unsafe {
            libc::ioctl(self.fd, EVIOCGRAB, 0i32);
            libc::close(self.fd);
        }
    }
}
