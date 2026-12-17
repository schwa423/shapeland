// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thread profile and core-type observations on macOS.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::marker::PhantomData;
use std::ptr::{self, NonNull};

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_core_foundation::{CFData, CFNumber, CFRetained, CFString, CFType};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};

use super::{CoreMap, PolicyReadback, ProcessCpuTime, QosClass, TimeConstraint, Timebase};
use crate::{Item, Unavailable};

// `sys/qos.h`.
unsafe extern "C" {
    fn qos_class_self() -> u32;
}

// `os/workgroup_base.h`: the opaque structures' sizes on LP64.
const OS_WORKGROUP_JOIN_TOKEN_SIZE: usize = 36;

// `os/workgroup_base.h`, `struct os_workgroup_join_token_opaque_s`.
#[repr(C)]
struct JoinToken {
    sig: u32,
    opaque: [u8; OS_WORKGROUP_JOIN_TOKEN_SIZE],
}

// `os/clock.h`, `os_clockid_t`.
const OS_CLOCK_MACH_ABSOLUTE_TIME: u32 = 32;

// `AudioToolbox/AudioWorkInterval.h`.
#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioWorkIntervalCreate(name: *const c_char, clock: u32, attr: *mut c_void) -> *mut c_void;
}

// `os/workgroup_object.h`, `os/workgroup_interval.h`, `os/object.h`
// (libSystem).
unsafe extern "C" {
    fn os_workgroup_join(wg: *mut c_void, token_out: *mut JoinToken) -> c_int;
    fn os_workgroup_leave(wg: *mut c_void, token: *mut JoinToken);
    fn os_workgroup_max_parallel_threads(wg: *mut c_void, attr: *mut c_void) -> c_int;
    fn os_workgroup_interval_start(
        wg: *mut c_void,
        start: u64,
        deadline: u64,
        data: *mut c_void,
    ) -> c_int;
    fn os_workgroup_interval_finish(wg: *mut c_void, data: *mut c_void) -> c_int;
    fn os_release(object: *mut c_void);
}

// `IOKit/IOKitLib.h`; `io_object_t` and its kin are `mach_port_t`.
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    static kIOMainPortDefault: u32;
    fn IORegistryEntryFromPath(main_port: u32, path: *const c_char) -> u32;
    fn IORegistryEntryGetChildIterator(
        entry: u32,
        plane: *const c_char,
        iterator: *mut u32,
    ) -> c_int;
    fn IOIteratorNext(iterator: u32) -> u32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: *const CFString,
        allocator: *const c_void,
        options: u32,
    ) -> *mut CFType;
    fn IOObjectRelease(object: u32) -> c_int;
}

// `sys/resource.h`, `struct rusage_info_v6` (`libc` declares up to v4).
#[repr(C)]
#[derive(Default)]
struct RusageInfoV6 {
    ri_uuid: [u8; 16],
    ri_user_time: u64,
    ri_system_time: u64,
    ri_pkg_idle_wkups: u64,
    ri_interrupt_wkups: u64,
    ri_pageins: u64,
    ri_wired_size: u64,
    ri_resident_size: u64,
    ri_phys_footprint: u64,
    ri_proc_start_abstime: u64,
    ri_proc_exit_abstime: u64,
    ri_child_user_time: u64,
    ri_child_system_time: u64,
    ri_child_pkg_idle_wkups: u64,
    ri_child_interrupt_wkups: u64,
    ri_child_pageins: u64,
    ri_child_elapsed_abstime: u64,
    ri_diskio_bytesread: u64,
    ri_diskio_byteswritten: u64,
    ri_cpu_time_qos_default: u64,
    ri_cpu_time_qos_maintenance: u64,
    ri_cpu_time_qos_background: u64,
    ri_cpu_time_qos_utility: u64,
    ri_cpu_time_qos_legacy: u64,
    ri_cpu_time_qos_user_initiated: u64,
    ri_cpu_time_qos_user_interactive: u64,
    ri_billed_system_time: u64,
    ri_serviced_system_time: u64,
    ri_logical_writes: u64,
    ri_lifetime_max_phys_footprint: u64,
    ri_instructions: u64,
    ri_cycles: u64,
    ri_billed_energy: u64,
    ri_serviced_energy: u64,
    ri_interval_max_phys_footprint: u64,
    ri_runnable_time: u64,
    ri_flags: u64,
    ri_user_ptime: u64,
    ri_system_ptime: u64,
    ri_pinstructions: u64,
    ri_pcycles: u64,
    ri_energy_nj: u64,
    ri_penergy_nj: u64,
    ri_secure_time_in_system: u64,
    ri_secure_ptime_in_system: u64,
    ri_neural_footprint: u64,
    ri_lifetime_max_neural_footprint: u64,
    ri_interval_max_neural_footprint: u64,
    ri_conclave_footprint: u64,
    ri_page_wait_time_mach: u64,
    ri_page_cache_hits: u64,
    ri_reserved: [u64; 6],
}

// `sys/resource.h`.
const RUSAGE_INFO_V6: c_int = 6;

/// The Mach timebase (`mach_timebase_info`).
// `libc` marks its Mach declarations deprecated in favour of the `mach2`
// crate, which is not a dependency.
#[allow(deprecated)]
pub fn timebase() -> Item<Timebase> {
    let mut info = libc::mach_timebase_info { numer: 0, denom: 0 };
    // SAFETY: `info` is a valid, writable `mach_timebase_info` for the call.
    let rc = unsafe { libc::mach_timebase_info(&mut info) };
    if rc != 0 || info.numer == 0 || info.denom == 0 {
        return Err(Unavailable::new(format!(
            "mach_timebase_info returned {rc}"
        )));
    }
    Ok(Timebase {
        numer: info.numer,
        denom: info.denom,
    })
}

/// `mach_absolute_time()`: the current time in Mach ticks.
#[allow(deprecated)]
pub fn now_ticks() -> Item<u64> {
    // SAFETY: takes no arguments and only reads the clock.
    Ok(unsafe { libc::mach_absolute_time() })
}

/// The calling thread's CPU time, nanoseconds
/// (`clock_gettime(CLOCK_THREAD_CPUTIME_ID)`).
pub fn thread_cpu_ns() -> Item<u64> {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid, writable `timespec` for the call.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    if rc != 0 {
        return Err(Unavailable::new(
            "clock_gettime(CLOCK_THREAD_CPUTIME_ID) failed",
        ));
    }
    Ok(ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64)
}

/// Sets the calling thread's quality of service
/// (`pthread_set_qos_class_self_np(class, 0)`). [`QosClass::Other`] is
/// refused.
pub fn set_qos_self(class: QosClass) -> Item<()> {
    use libc::qos_class_t as Q;
    let c = match class {
        QosClass::UserInteractive => Q::QOS_CLASS_USER_INTERACTIVE,
        QosClass::UserInitiated => Q::QOS_CLASS_USER_INITIATED,
        QosClass::Default => Q::QOS_CLASS_DEFAULT,
        QosClass::Utility => Q::QOS_CLASS_UTILITY,
        QosClass::Background => Q::QOS_CLASS_BACKGROUND,
        QosClass::Unspecified => Q::QOS_CLASS_UNSPECIFIED,
        QosClass::Other(v) => {
            return Err(Unavailable::new(format!("no QoS class 0x{v:x} to set")));
        }
    };
    // SAFETY: `c` is a valid `qos_class_t`; the call changes only the
    // calling thread.
    let rc = unsafe { libc::pthread_set_qos_class_self_np(c, 0) };
    if rc != 0 {
        return Err(Unavailable::new(format!(
            "pthread_set_qos_class_self_np returned {rc}"
        )));
    }
    Ok(())
}

/// The calling thread's quality of service (`qos_class_self`).
pub fn qos_self() -> Item<QosClass> {
    // SAFETY: takes no arguments and only reads the calling thread's state.
    Ok(QosClass::from_raw(unsafe { qos_class_self() }))
}

/// The calling thread's Mach port, without taking a new reference.
fn this_thread() -> libc::mach_port_t {
    // SAFETY: `pthread_self` is the calling thread, which outlives this
    // call; `pthread_mach_thread_np` returns its port without a new
    // reference, so nothing must be deallocated.
    unsafe { libc::pthread_mach_thread_np(libc::pthread_self()) }
}

/// Sets the time-constraint policy on the calling thread
/// (`thread_policy_set(THREAD_TIME_CONSTRAINT_POLICY)`).
pub fn set_time_constraint(policy: &TimeConstraint) -> Item<()> {
    let mut p = libc::thread_time_constraint_policy_data_t {
        period: policy.period,
        computation: policy.computation,
        constraint: policy.constraint,
        preemptible: policy.preemptible as libc::boolean_t,
    };
    let count = (size_of::<libc::thread_time_constraint_policy_data_t>()
        / size_of::<libc::integer_t>()) as libc::mach_msg_type_number_t;
    // SAFETY: `p` is a `thread_time_constraint_policy` of exactly `count`
    // integers, live for the call; the thread port is the calling thread's.
    let kr = unsafe {
        libc::thread_policy_set(
            this_thread(),
            libc::THREAD_TIME_CONSTRAINT_POLICY as _,
            (&mut p as *mut libc::thread_time_constraint_policy_data_t).cast(),
            count,
        )
    };
    if kr != libc::KERN_SUCCESS {
        return Err(Unavailable::new(format!(
            "thread_policy_set(THREAD_TIME_CONSTRAINT_POLICY) returned {kr}"
        )));
    }
    Ok(())
}

/// The calling thread's time-constraint policy
/// (`thread_policy_get(THREAD_TIME_CONSTRAINT_POLICY)`); `is_default` is
/// true when the thread does not have the policy.
pub fn time_constraint() -> Item<PolicyReadback<TimeConstraint>> {
    let mut p = libc::thread_time_constraint_policy_data_t {
        period: 0,
        computation: 0,
        constraint: 0,
        preemptible: 0,
    };
    let mut count = (size_of::<libc::thread_time_constraint_policy_data_t>()
        / size_of::<libc::integer_t>()) as libc::mach_msg_type_number_t;
    let mut get_default: libc::boolean_t = 0;
    // SAFETY: `p` has room for `count` integers, and `count` and
    // `get_default` are writable, all live for the call.
    let kr = unsafe {
        libc::thread_policy_get(
            this_thread(),
            libc::THREAD_TIME_CONSTRAINT_POLICY as _,
            (&mut p as *mut libc::thread_time_constraint_policy_data_t).cast(),
            &mut count,
            &mut get_default,
        )
    };
    if kr != libc::KERN_SUCCESS {
        return Err(Unavailable::new(format!(
            "thread_policy_get(THREAD_TIME_CONSTRAINT_POLICY) returned {kr}"
        )));
    }
    Ok(PolicyReadback {
        value: TimeConstraint {
            period: p.period,
            computation: p.computation,
            constraint: p.constraint,
            preemptible: p.preemptible != 0,
        },
        is_default: get_default != 0,
    })
}

/// Returns the calling thread to the standard (timeshare) policy
/// (`thread_policy_set(THREAD_STANDARD_POLICY)`), leaving the
/// time-constraint policy.
pub fn set_standard_policy() -> Item<()> {
    let mut p = libc::thread_standard_policy { no_data: 0 };
    // SAFETY: the standard policy carries no data: a count of 0 makes the
    // kernel read nothing from `p`, which is live for the call anyway.
    let kr = unsafe {
        libc::thread_policy_set(
            this_thread(),
            libc::THREAD_STANDARD_POLICY as _,
            (&mut p as *mut libc::thread_standard_policy).cast(),
            0,
        )
    };
    if kr != libc::KERN_SUCCESS {
        return Err(Unavailable::new(format!(
            "thread_policy_set(THREAD_STANDARD_POLICY) returned {kr}"
        )));
    }
    Ok(())
}

/// Whether the calling thread is timeshare
/// (`thread_policy_get(THREAD_EXTENDED_POLICY)`'s `timeshare`). It is
/// recorded, and is not a readback of the time-constraint policy: on
/// macOS 26.6.2 a thread under the time-constraint policy reads `true`
/// with the default flag set; a thread that set nothing also reads
/// `true`, with the default flag clear.
pub fn timeshare() -> Item<PolicyReadback<bool>> {
    let mut p = libc::thread_extended_policy_data_t { timeshare: 0 };
    let mut count = (size_of::<libc::thread_extended_policy_data_t>()
        / size_of::<libc::integer_t>()) as libc::mach_msg_type_number_t;
    let mut get_default: libc::boolean_t = 0;
    // SAFETY: `p` has room for `count` integers, and `count` and
    // `get_default` are writable, all live for the call.
    let kr = unsafe {
        libc::thread_policy_get(
            this_thread(),
            libc::THREAD_EXTENDED_POLICY as _,
            (&mut p as *mut libc::thread_extended_policy_data_t).cast(),
            &mut count,
            &mut get_default,
        )
    };
    if kr != libc::KERN_SUCCESS {
        return Err(Unavailable::new(format!(
            "thread_policy_get(THREAD_EXTENDED_POLICY) returned {kr}"
        )));
    }
    Ok(PolicyReadback {
        value: p.timeshare != 0,
        is_default: get_default != 0,
    })
}

/// An audio workgroup interval (`AudioWorkIntervalCreate`, clock
/// `OS_CLOCK_MACH_ABSOLUTE_TIME`), released when dropped.
pub struct Workgroup {
    wg: NonNull<c_void>,
}

impl Workgroup {
    /// Creates a workgroup interval named `name` whose timestamps are Mach
    /// absolute time.
    pub fn create(name: &str) -> Item<Workgroup> {
        let name = std::ffi::CString::new(name)
            .map_err(|_| Unavailable::new("a workgroup name with a NUL byte"))?;
        // SAFETY: `name` is a NUL-terminated string live for the call; a
        // null attribute asks for the default attributes; the clock is one
        // `os/clock.h` names.
        let wg = unsafe {
            AudioWorkIntervalCreate(name.as_ptr(), OS_CLOCK_MACH_ABSOLUTE_TIME, ptr::null_mut())
        };
        NonNull::new(wg)
            .map(|wg| Workgroup { wg })
            .ok_or_else(|| Unavailable::new("AudioWorkIntervalCreate returned null"))
    }

    /// Joins the calling thread to the workgroup (`os_workgroup_join`).
    /// The harness sets the time-constraint policy first (design/009,
    /// "The thread profile"); the system does not require it: on macOS
    /// 26.6.2 a thread without the policy joins too. A thread that is
    /// already a member of a workgroup is refused (`EALREADY`). The
    /// membership must be left on the same thread (it is not `Send`);
    /// dropping it leaves.
    pub fn join(&self) -> Item<Membership<'_>> {
        let mut token = Box::new(JoinToken {
            sig: 0,
            opaque: [0; OS_WORKGROUP_JOIN_TOKEN_SIZE],
        });
        // SAFETY: `self.wg` is a live workgroup; `token` is a writable join
        // token of the SDK's layout, boxed so that it does not move before
        // `os_workgroup_leave` reads it.
        let rc = unsafe { os_workgroup_join(self.wg.as_ptr(), &mut *token) };
        if rc != 0 {
            return Err(Unavailable::new(format!("os_workgroup_join returned {rc}")));
        }
        Ok(Membership {
            wg: self,
            token: Some(token),
            _not_send: PhantomData,
        })
    }

    /// The workgroup's suggested maximum of parallel threads
    /// (`os_workgroup_max_parallel_threads`).
    pub fn max_parallel_threads(&self) -> i32 {
        // SAFETY: `self.wg` is a live workgroup; a null attribute is
        // documented as allowed.
        unsafe { os_workgroup_max_parallel_threads(self.wg.as_ptr(), ptr::null_mut()) }
    }
}

impl Drop for Workgroup {
    fn drop(&mut self) {
        // SAFETY: `self.wg` was returned by `AudioWorkIntervalCreate`, which
        // gives the caller a reference; this releases it once, and every
        // `Membership` borrowing `self` has been dropped (left) before.
        unsafe { os_release(self.wg.as_ptr()) }
    }
}

/// The calling thread's membership of a [`Workgroup`]; leaves when
/// dropped.
pub struct Membership<'a> {
    wg: &'a Workgroup,
    token: Option<Box<JoinToken>>,
    // The token must be left on the thread that joined.
    _not_send: PhantomData<*const ()>,
}

impl Membership<'_> {
    /// Starts an interval of the workgroup (`os_workgroup_interval_start`)
    /// from `start` to `deadline`, both Mach absolute time. Fails when an
    /// interval is already started. It is a method of the membership
    /// because on a thread that is not a member the call traps (macOS
    /// 26.6.2, though the header documents an error return).
    pub fn interval_start(&self, start: u64, deadline: u64) -> Item<()> {
        // SAFETY: `self.wg` is a live interval workgroup that the calling
        // thread is a member of (`self` is not `Send`); the data argument
        // is documented as unused and to be null.
        let rc = unsafe {
            os_workgroup_interval_start(self.wg.wg.as_ptr(), start, deadline, ptr::null_mut())
        };
        if rc != 0 {
            return Err(Unavailable::new(format!(
                "os_workgroup_interval_start returned {rc}"
            )));
        }
        Ok(())
    }

    /// Finishes the started interval (`os_workgroup_interval_finish`).
    pub fn interval_finish(&self) -> Item<()> {
        // SAFETY: `self.wg` is a live interval workgroup that the calling
        // thread is a member of (`self` is not `Send`); the data argument
        // is documented as unused and to be null.
        let rc = unsafe { os_workgroup_interval_finish(self.wg.wg.as_ptr(), ptr::null_mut()) };
        if rc != 0 {
            return Err(Unavailable::new(format!(
                "os_workgroup_interval_finish returned {rc}"
            )));
        }
        Ok(())
    }

    /// Leaves the workgroup (`os_workgroup_leave`).
    pub fn leave(mut self) {
        self.leave_inner();
    }

    fn leave_inner(&mut self) {
        if let Some(mut token) = self.token.take() {
            // SAFETY: `token` was filled by a successful `os_workgroup_join`
            // of this workgroup on this thread (`Membership` is not `Send`)
            // and is left once.
            unsafe { os_workgroup_leave(self.wg.wg.as_ptr(), &mut *token) }
        }
    }
}

impl Drop for Membership<'_> {
    fn drop(&mut self) {
        self.leave_inner();
    }
}

/// A process activity (`NSProcessInfo beginActivityWithOptions:reason:`),
/// ended when dropped.
pub struct Activity {
    token: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    options: u64,
}

impl Activity {
    /// Begins an activity with `options` (for example
    /// [`super::ACTIVITY_USER_INTERACTIVE`]) and `reason`.
    pub fn begin(options: u64, reason: &str) -> Item<Activity> {
        let info = NSProcessInfo::processInfo();
        let token = info.beginActivityWithOptions_reason(
            NSActivityOptions(options),
            &NSString::from_str(reason),
        );
        Ok(Activity {
            token: Some(token),
            options,
        })
    }

    /// The options the activity was begun with.
    pub fn options(&self) -> u64 {
        self.options
    }

    /// Ends the activity.
    pub fn end(mut self) {
        self.end_inner();
    }

    fn end_inner(&mut self) {
        if let Some(token) = self.token.take() {
            // SAFETY: `token` is the object `beginActivityWithOptions:reason:`
            // returned, as `endActivity:` requires, and is ended once.
            unsafe { NSProcessInfo::processInfo().endActivity(&token) }
        }
    }
}

impl Drop for Activity {
    fn drop(&mut self) {
        self.end_inner();
    }
}

/// The CPU the calling thread is on at the call (`pthread_cpu_number_np`).
pub fn cpu_number() -> Item<u32> {
    let mut cpu: libc::size_t = 0;
    // SAFETY: `cpu` is a valid, writable `size_t` for the call.
    let rc = unsafe { libc::pthread_cpu_number_np(&mut cpu) };
    if rc != 0 {
        return Err(Unavailable::new(format!(
            "pthread_cpu_number_np returned {rc}"
        )));
    }
    Ok(cpu as u32)
}

/// The integer value of a `sysctl` by name.
pub(crate) fn sysctl_u32(name: &CStr) -> Item<u32> {
    let mut v: u32 = 0;
    let mut len: libc::size_t = size_of::<u32>();
    // SAFETY: `name` is NUL-terminated; `v` and `len` are writable and
    // `len` holds `v`'s size; no new value is written.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&mut v as *mut u32).cast(),
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len != size_of::<u32>() {
        return Err(Unavailable::new(format!("sysctl {name:?} failed")));
    }
    Ok(v)
}

/// The kernel's P and E CPU counts: `hw.perflevel0.logicalcpu` and
/// `hw.perflevel1.logicalcpu` (perflevel 0 is the highest performance);
/// E is 0 when `hw.nperflevels` is 1.
pub fn perflevel_counts() -> Item<(u32, u32)> {
    let levels = sysctl_u32(c"hw.nperflevels")?;
    let p = sysctl_u32(c"hw.perflevel0.logicalcpu")?;
    let e = if levels >= 2 {
        sysctl_u32(c"hw.perflevel1.logicalcpu")?
    } else {
        0
    };
    Ok((p, e))
}

/// A CF property of an IORegistry entry, or `None`.
fn registry_property(entry: u32, key: &str) -> Option<CFRetained<CFType>> {
    let key = CFString::from_str(key);
    // SAFETY: `entry` is a live registry entry; `key` is a CFString live
    // for the call; a null allocator is the default. The result follows
    // the create rule, so `CFRetained::from_raw` takes its reference.
    unsafe {
        let p = IORegistryEntryCreateCFProperty(entry, &*key, ptr::null(), 0);
        NonNull::new(p).map(|p| CFRetained::from_raw(p))
    }
}

/// The CPU to core-type map from the device tree: each child of
/// `IODeviceTree:/cpus` gives its `logical-cpu-id` (a number) and its
/// `cluster-type` (data whose first byte is `P` or `E`).
pub fn core_map() -> Item<CoreMap> {
    // SAFETY: the path is NUL-terminated; `kIOMainPortDefault` is a
    // constant the framework exports.
    let cpus =
        unsafe { IORegistryEntryFromPath(kIOMainPortDefault, c"IODeviceTree:/cpus".as_ptr()) };
    if cpus == 0 {
        return Err(Unavailable::new("no IODeviceTree:/cpus entry"));
    }
    let mut iter: u32 = 0;
    // SAFETY: `cpus` is a live entry, the plane name is NUL-terminated and
    // `iter` is writable.
    let kr = unsafe { IORegistryEntryGetChildIterator(cpus, c"IODeviceTree".as_ptr(), &mut iter) };
    // SAFETY: `cpus` came from `IORegistryEntryFromPath` and is released
    // once; the iterator holds its own references to the children.
    unsafe { IOObjectRelease(cpus) };
    if kr != 0 {
        return Err(Unavailable::new(format!(
            "IORegistryEntryGetChildIterator returned {kr}"
        )));
    }
    let mut map = CoreMap::default();
    let mut problem = None;
    loop {
        // SAFETY: `iter` is a live iterator; each entry it returns is
        // released below.
        let child = unsafe { IOIteratorNext(iter) };
        if child == 0 {
            break;
        }
        let id = registry_property(child, "logical-cpu-id")
            .and_then(|v| v.downcast_ref::<CFNumber>().and_then(|n| n.as_i64()));
        let kind = registry_property(child, "cluster-type")
            .and_then(|v| v.downcast_ref::<CFData>().map(|d| d.to_vec()))
            .and_then(|b| super::parse_cluster_type(&b));
        // SAFETY: `child` came from `IOIteratorNext` and is released once.
        unsafe { IOObjectRelease(child) };
        match (id, kind) {
            (Some(id), Some(kind)) if id >= 0 => {
                map.cpus.insert(id as u32, kind);
            }
            _ => problem = Some("a cpu entry without logical-cpu-id or cluster-type"),
        }
    }
    // SAFETY: `iter` came from `IORegistryEntryGetChildIterator` and is
    // released once.
    unsafe { IOObjectRelease(iter) };
    if let Some(p) = problem {
        return Err(Unavailable::new(p));
    }
    if map.cpus.is_empty() {
        return Err(Unavailable::new("IODeviceTree:/cpus has no cpu entries"));
    }
    Ok(map)
}

/// The process's CPU time, total and on P cores
/// (`proc_pid_rusage(getpid(), RUSAGE_INFO_V6)`), in nanoseconds. On
/// Apple silicon the structure's times are Mach absolute time units; they
/// are converted with [`timebase`].
pub fn process_cpu_time() -> Item<ProcessCpuTime> {
    let tb = timebase()?;
    let mut info = RusageInfoV6::default();
    // SAFETY: `info` is a writable `rusage_info_v6` of the SDK's layout,
    // which is what the flavor `RUSAGE_INFO_V6` writes; the pid is ours.
    let rc = unsafe {
        libc::proc_pid_rusage(
            libc::getpid(),
            RUSAGE_INFO_V6,
            (&mut info as *mut RusageInfoV6).cast(),
        )
    };
    if rc != 0 {
        return Err(Unavailable::new(format!(
            "proc_pid_rusage(RUSAGE_INFO_V6) returned {rc}"
        )));
    }
    Ok(ProcessCpuTime {
        user_ns: tb.ticks_to_ns(info.ri_user_time),
        system_ns: tb.ticks_to_ns(info.ri_system_time),
        user_p_ns: tb.ticks_to_ns(info.ri_user_ptime),
        system_p_ns: tb.ticks_to_ns(info.ri_system_ptime),
    })
}

/// The process's user plus system CPU time by `getrusage(RUSAGE_SELF)`,
/// nanoseconds: a cross-check of [`process_cpu_time`]'s units.
pub fn rusage_self_cpu_ns() -> Item<u64> {
    // SAFETY: `rusage` is plain data, for which all zero bytes are valid.
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `ru` is a writable `rusage` for the call.
    let rc = unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) };
    if rc != 0 {
        return Err(Unavailable::new("getrusage(RUSAGE_SELF) failed"));
    }
    let ns = |t: libc::timeval| t.tv_sec as u64 * 1_000_000_000 + t.tv_usec as u64 * 1000;
    Ok(ns(ru.ru_utime) + ns(ru.ru_stime))
}
