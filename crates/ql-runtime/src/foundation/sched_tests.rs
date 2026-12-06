//! `SchedCore` 单测：不依赖裸机目标，在宿主 `cargo test` 下直接验证状态机语义。
//!
//! S5.1 还没有 `PendSV` 切换，所以测试用两种方式驱动状态机：
//! - 真实的"根上下文 yield → 任务"路径（覆盖就绪队列、根挂起/恢复）；
//! - [`enter_ready`] 测试夹具直接弹出就绪队首并设为 current，用来摆出
//!   "两个任务互相 join" 之类需要多步切换的局面。

use super::super::task_table::{NO_TASK, TaskState};
use super::*;
use core::ptr;

type TestSched = SchedCore<4, 16, 8, 2>;

extern "C" fn noop(_env: *mut u8, _out: *mut u8) {}

fn new_sched() -> TestSched {
    TestSched::new()
}

/// 测试夹具：把就绪队首直接置为 Running 并设为 current（代替一次上下文切换）。
fn enter_ready(sched: &mut TestSched, expected: u16) {
    let index = sched.ready.pop_front().expect("就绪队列不应为空");
    assert_eq!(index, expected, "就绪队列顺序必须是 FIFO");
    sched.tasks.get_mut(index).state = TaskState::Running;
    sched.current = index;
}

fn spawn(sched: &mut TestSched, env: &[u8]) -> u16 {
    // 栈槽下标用 env 长度凑一个稳定值；S5.1 状态机不接触栈池。
    let stack_slot = env.len() as u16;
    unsafe {
        sched
            .spawn(
                noop,
                env.as_ptr(),
                env.len(),
                env.len().min(8),
                stack_slot,
                ptr::null_mut(),
                false,
            )
            .expect("spawn 应当成功")
    }
}

fn spawn_in_scope(sched: &mut TestSched, stack_slot: u16) -> u16 {
    unsafe {
        sched
            .spawn(noop, ptr::null(), 0, 0, stack_slot, ptr::null_mut(), true)
            .expect("作用域内 spawn 应当成功")
    }
}

#[test]
fn spawn_sets_ready_state_and_copies_env() {
    let mut sched = new_sched();
    let env = [7u8, 8, 9];
    let index = spawn(&mut sched, &env);
    assert_eq!(index, 0);
    let record = sched.record(index);
    assert_eq!(record.state, TaskState::Ready);
    assert_eq!(record.env_size, 3);
    assert_eq!(&record.env[..3], &env);
    assert_eq!(record.stack_slot, 3);
    assert_eq!(record.scope, super::super::task_table::NO_SCOPE);
    assert_eq!(sched.live_tasks(), 1);
    assert_eq!(sched.ready_len(), 1);
    assert_eq!(sched.stats().tasks_spawned, 1);
    // 就绪任务还没开始跑：current 仍是根上下文。
    assert_eq!(sched.current(), NO_TASK);
}

#[test]
fn spawn_rejects_null_env_and_oversize_buffers() {
    let mut sched = new_sched();
    unsafe {
        assert_eq!(
            sched.spawn(noop, ptr::null(), 2, 0, 0, ptr::null_mut(), false),
            Err(SchedError::NullEnv { env_size: 2 })
        );
    }
    let mut big_env = [0u8; 17];
    unsafe {
        assert_eq!(
            sched.spawn(noop, big_env.as_mut_ptr(), 17, 0, 0, ptr::null_mut(), false),
            Err(SchedError::EnvTooLarge {
                requested: 17,
                capacity: 16
            })
        );
        assert_eq!(
            sched.spawn(noop, big_env.as_mut_ptr(), 1, 9, 0, ptr::null_mut(), false),
            Err(SchedError::OutTooLarge {
                requested: 9,
                capacity: 8
            })
        );
    }
    assert_eq!(sched.live_tasks(), 0);
}

#[test]
fn ready_queue_is_fifo_and_yield_round_robins() {
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    spawn(&mut sched, &[1]);
    spawn(&mut sched, &[2, 3]);
    // 根上下文 yield：就绪队列非空，切到第一个任务。
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    assert_eq!(sched.current(), 0);
    // fiber 0 yield：自己排到队尾，队列 [1, 2, 0]。
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(1));
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(2));
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    assert_eq!(sched.stats().context_switches, 4);
}

#[test]
fn yield_with_only_self_is_an_empty_switch() {
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    // 队列里只有自己：放回队尾再弹出，等价空切换。
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::Stay);
    assert_eq!(sched.current(), 0);
    assert_eq!(sched.record(0).state, TaskState::Running);
}

#[test]
fn park_blocks_and_wake_resumes() {
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    spawn(&mut sched, &[1]);
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    // park 后切到第二个任务。
    assert_eq!(sched.park().unwrap(), SwitchPlan::ToTask(1));
    assert_eq!(sched.record(0).state, TaskState::Blocked);
    assert_eq!(sched.record(0).wait_reason, "park");
    sched.resume_context();
    assert_eq!(sched.record(1).state, TaskState::Running);
    // 唤醒任务 0：Blocked → Ready 入队。
    sched.wake(0).unwrap();
    assert_eq!(sched.record(0).state, TaskState::Ready);
    assert_eq!(sched.ready_len(), 1);
    // 任务 1 yield：任务 0 出队运行。
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    assert_eq!(sched.record(0).state, TaskState::Running);
    assert_eq!(sched.record(0).wait_reason, "");
    assert_eq!(sched.record(0).wait_target, NO_TASK);
    assert_eq!(sched.stats().parks, 1);
    assert_eq!(sched.stats().wakes, 1);
}

#[test]
fn wake_of_running_fiber_is_a_pending_permit() {
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    // Running 中收到唤醒：不改变状态，只记许可。
    sched.wake(0).unwrap();
    assert!(sched.record(0).wake_pending);
    assert_eq!(sched.record(0).state, TaskState::Running);
    // 下一次 park 立即返回（不丢唤醒），不产生切换。
    assert_eq!(sched.park().unwrap(), SwitchPlan::Stay);
    assert!(!sched.record(0).wake_pending);
    assert_eq!(sched.stats().parks, 1);
}

#[test]
fn join_done_returns_result_and_consumes_handle() {
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    // 任务跑完切回根上下文。
    assert_eq!(sched.finish_current().unwrap(), SwitchPlan::ToRoot);
    assert_eq!(sched.record(0).state, TaskState::Done);
    assert_eq!(sched.current(), NO_TASK);
    sched.resume_context();
    let expected = sched.record(0).out.as_ptr() as *mut u8;
    match sched.join(0).unwrap() {
        JoinOutcome::Ready(out) => assert_eq!(out, expected),
        other => panic!("已完成任务 join 应立即返回，得到 {other:?}"),
    }
    assert!(sched.record(0).joined);
    assert_eq!(sched.join(0).unwrap_err(), SchedError::DoubleJoin { id: 1 });
}

#[test]
fn join_blocks_then_target_finish_wakes_joiner() {
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    spawn(&mut sched, &[0]);
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    // 任务 0 join 任务 1：登记唯一等待者并切到任务 1。
    match sched.join(1).unwrap() {
        JoinOutcome::Blocked(SwitchPlan::ToTask(1)) => {}
        other => panic!("join 未完成的任务应阻塞并切到它，得到 {other:?}"),
    }
    assert_eq!(sched.record(0).state, TaskState::Blocked);
    assert_eq!(sched.record(0).wait_reason, "join");
    assert_eq!(
        sched.record(1).joiner,
        super::super::task_table::Waiter::Task(0)
    );
    sched.resume_context();
    // 任务 1 结束：唤醒任务 0 并切回去。
    assert_eq!(sched.finish_current().unwrap(), SwitchPlan::ToTask(0));
    assert_eq!(sched.record(0).state, TaskState::Running);
    sched.resume_context();
    let expected = sched.record(1).out.as_ptr() as *mut u8;
    assert_eq!(sched.complete_join(1).unwrap(), expected);
    assert!(sched.record(1).joined);
    assert_eq!(sched.free(1).unwrap(), Some(1));
    assert_eq!(sched.live_tasks(), 1);
    assert_eq!(sched.stats().tasks_freed, 1);
}

#[test]
fn join_error_paths_are_contract_violations() {
    // join 自己
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    assert_eq!(sched.join(0).unwrap_err(), SchedError::JoinSelf { id: 1 });

    // 同一目标只允许一个等待者
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    spawn(&mut sched, &[0]);
    spawn(&mut sched, &[1, 2]);
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    match sched.join(2).unwrap() {
        JoinOutcome::Blocked(SwitchPlan::ToTask(1)) => {}
        other => panic!("期望切到任务 1，得到 {other:?}"),
    }
    sched.resume_context();
    assert_eq!(
        sched.join(2).unwrap_err(),
        SchedError::MultipleWaiters { id: 3 }
    );

    // join 已 detach 的任务
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    assert_eq!(sched.detach(0).unwrap(), None);
    assert_eq!(
        sched.join(0).unwrap_err(),
        SchedError::JoinDetached { id: 1 }
    );
}

#[test]
fn detach_finished_reclaims_record_and_reports_stack() {
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    spawn(&mut sched, &[0]);
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    assert_eq!(sched.finish_current().unwrap(), SwitchPlan::ToTask(1));
    sched.resume_context();
    let stale = sched.task_ptr(0);
    // 已完成任务 detach：记录立即回收，栈槽交还调用方。
    assert_eq!(sched.detach(0).unwrap(), Some(0));
    assert_eq!(sched.live_tasks(), 1);
    assert_eq!(sched.stats().tasks_freed, 1);
    assert_eq!(sched.require(stale), Err(SchedError::InvalidTaskHandle));
    // 未完成任务（此刻在跑的任务 1）detach 只是转后台；再次 detach 是违约。
    assert_eq!(sched.detach(1).unwrap(), None);
    assert!(sched.is_detached(1));
    assert_eq!(
        sched.detach(1).unwrap_err(),
        SchedError::DetachTwice { id: 2 }
    );
}

#[test]
fn free_checks_completion_and_scope_ownership() {
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    assert_eq!(
        sched.free(0).unwrap_err(),
        SchedError::FreeUnfinished { id: 1 }
    );

    // 作用域挂靠的任务必须由 scope_exit 回收。
    let mut sched = new_sched();
    let handle = sched.scope_enter().unwrap();
    spawn_in_scope(&mut sched, 0);
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    assert_eq!(sched.finish_current().unwrap(), SwitchPlan::ToRoot);
    sched.resume_context();
    assert_eq!(
        sched.free(0).unwrap_err(),
        SchedError::FreeScopeAttached { id: 1 }
    );
    let exit = sched.scope_exit(handle).unwrap();
    assert!(exit.pending.is_empty());
    assert_eq!(exit.released.len(), 1);
    assert_eq!(sched.live_tasks(), 0);
}

#[test]
fn deadlock_diagnostic_names_the_blocked_context() {
    // 两个任务互相 join：A join B 阻塞后，B 再 join A，队列必然为空。
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    spawn(&mut sched, &[0]);
    enter_ready(&mut sched, 0);
    match sched.join(1).unwrap() {
        JoinOutcome::Blocked(SwitchPlan::ToTask(1)) => {}
        other => panic!("期望切到任务 1，得到 {other:?}"),
    }
    let error = sched.join(0).unwrap_err();
    let text = format!("{error}");
    assert!(
        text.starts_with("deadlock: no runnable task; current = fiber #2 (blocked on join)"),
        "{text}"
    );
    assert!(text.contains("ready queue = 0"), "{text}");
    assert!(text.contains("root waiting on = none"), "{text}");
    assert!(matches!(
        error,
        SchedError::Deadlock {
            current_id: Some(2),
            ..
        }
    ));
}

#[test]
fn root_deadlock_diagnostic_mentions_root_context() {
    let mut sched = new_sched();
    sched.root_suspended = true;
    sched.root_wait_reason = "join";
    let error = sched.resolve_next().unwrap_err();
    let text = format!("{error}");
    assert!(
        text.starts_with(
            "deadlock: no runnable task; current = root context (root is blocked (join))"
        ),
        "{text}"
    );
}

#[test]
fn scope_exit_joins_in_spawn_order_and_checks_nesting() {
    let mut sched = new_sched();
    let outer = sched.scope_enter().unwrap();
    let inner = sched.scope_enter().unwrap();
    spawn_in_scope(&mut sched, 0);
    spawn_in_scope(&mut sched, 1);
    // 两个任务都跑完。
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    assert_eq!(sched.finish_current().unwrap(), SwitchPlan::ToTask(1));
    sched.resume_context();
    assert_eq!(sched.finish_current().unwrap(), SwitchPlan::ToRoot);
    sched.resume_context();
    // 先退外层是违约。
    assert_eq!(
        sched.scope_exit(outer).unwrap_err(),
        SchedError::ScopeOrderViolation
    );
    let mut exit = sched.scope_exit(inner).unwrap();
    assert!(exit.pending.is_empty());
    // 释放顺序 = spawn 顺序。
    assert_eq!(exit.released.pop_front(), Some(0));
    assert_eq!(exit.released.pop_front(), Some(1));
    assert_eq!(sched.live_tasks(), 0);
    let empty = sched.scope_exit(outer).unwrap();
    assert!(empty.pending.is_empty() && empty.released.is_empty());
    assert_eq!(
        sched.scope_exit(outer).unwrap_err(),
        SchedError::ScopeOrderViolation
    );
}

#[test]
fn scope_exit_reports_unfinished_tasks_for_join() {
    let mut sched = new_sched();
    let handle = sched.scope_enter().unwrap();
    spawn_in_scope(&mut sched, 0);
    spawn_in_scope(&mut sched, 1);
    // 只跑完第一个任务。
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    assert_eq!(sched.finish_current().unwrap(), SwitchPlan::ToTask(1));
    sched.resume_context();
    let mut exit = sched.scope_exit(handle).unwrap();
    assert_eq!(exit.pending.len(), 1);
    assert_eq!(exit.released.pop_front(), Some(0));
    // 任务 1 是 current，先结束它，再走"join + release_scope_task"路径。
    assert_eq!(sched.finish_current().unwrap(), SwitchPlan::ToRoot);
    sched.resume_context();
    assert!(matches!(sched.join(1).unwrap(), JoinOutcome::Ready(_)));
    assert_eq!(sched.release_scope_task(1).unwrap(), Some(1));
    assert_eq!(sched.live_tasks(), 0);
}

#[test]
fn spawn_outside_scope_needs_an_active_scope() {
    let mut sched = new_sched();
    unsafe {
        assert_eq!(
            sched.spawn(noop, ptr::null(), 0, 0, 0, ptr::null_mut(), true),
            Err(SchedError::NoActiveScope)
        );
    }
    assert_eq!(sched.live_tasks(), 0);
}

#[test]
fn finish_with_open_scope_is_rejected() {
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    enter_ready(&mut sched, 0);
    // 夹具：假装根上下文正挂在一次真实切换里，结束任务才能切回根。
    sched.root_suspended = true;
    sched.root_runnable = true;
    sched.scope_enter().unwrap();
    assert_eq!(
        sched.finish_current().unwrap_err(),
        SchedError::FinishWithOpenScopes { id: 1, count: 1 }
    );
    // 关掉作用域后可以正常结束。
    let handle = ScopeHandle { depth: 1 };
    sched.scope_exit(handle).unwrap();
    assert_eq!(sched.finish_current().unwrap(), SwitchPlan::ToRoot);
}

#[test]
fn pool_and_scope_capacity_are_fail_closed() {
    let mut sched = new_sched();
    for value in 0..4u8 {
        spawn(&mut sched, &[value]);
    }
    unsafe {
        assert_eq!(
            sched.spawn(noop, ptr::null(), 0, 0, 0, ptr::null_mut(), false),
            Err(SchedError::TaskPoolExhausted { capacity: 4 })
        );
    }
    let mut sched = new_sched();
    assert!(sched.scope_enter().is_ok());
    assert!(sched.scope_enter().is_ok());
    assert_eq!(
        sched.scope_enter().unwrap_err(),
        SchedError::ScopeStackOverflow { capacity: 2 }
    );
}

#[test]
fn root_park_is_rejected_and_empty_yield_stays() {
    let mut sched = new_sched();
    assert_eq!(sched.park().unwrap_err(), SchedError::ParkRoot);
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::Stay);
}

#[test]
fn reaping_releases_stack_once_then_free_drops_record() {
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    assert_eq!(sched.finish_current().unwrap(), SwitchPlan::ToRoot);
    sched.resume_context();
    // 已结束任务在 join 之前只回收栈槽（记录留给 join）。
    assert_eq!(sched.reap_finished(), Some(ReapItem::Stack(0)));
    assert_eq!(sched.reap_finished(), None);
    // 栈槽已归还，free 只释放记录。
    assert_eq!(sched.free(0).unwrap(), None);
    assert_eq!(sched.live_tasks(), 0);
}

#[test]
fn detached_finished_task_is_reaped_with_its_record() {
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    assert_eq!(sched.yield_now().unwrap(), SwitchPlan::ToTask(0));
    sched.resume_context();
    assert_eq!(sched.detach(0).unwrap(), None);
    assert_eq!(sched.finish_current().unwrap(), SwitchPlan::ToRoot);
    sched.resume_context();
    assert_eq!(sched.reap_finished(), Some(ReapItem::RecordAndStack(0)));
    assert_eq!(sched.reap_finished(), None);
    assert_eq!(sched.live_tasks(), 0);
    assert_eq!(sched.stats().tasks_freed, 1);
}

#[test]
fn cancel_flag_and_null_free_ownership_checks() {
    let mut sched = new_sched();
    spawn(&mut sched, &[]);
    assert!(!sched.is_cancelled(0));
    sched.cancel(0).unwrap();
    assert!(sched.is_cancelled(0));
    // detached 之后 cancel 是违约。
    assert_eq!(sched.detach(0).unwrap(), None);
    assert_eq!(
        sched.cancel(0).unwrap_err(),
        SchedError::CancelDetached { id: 1 }
    );
}
