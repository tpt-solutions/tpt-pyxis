// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// UNVERIFIED: not compiled yet.

/// Checks a stream of samples against the QF_LRA transition rules, one sample at a time.
/// A rejected sample is not used as the baseline for the next check, as on Android.
/// Not thread-safe: use from one queue.
public final class Validator {
    private var last: Sample?
    public private(set) var accepted = 0
    public private(set) var rejected = 0
    private var byReason: [Int32: Int] = [:]

    public init() {}

    /// Returns the reason code; 0 (`PyxisCore` accepted) if the sample was accepted.
    @discardableResult
    public func accept(_ next: Sample) -> Int32 {
        let reason = PyxisCore.checkTransition(prev: last, next: next)
        if reason == 0 {
            last = next
            accepted += 1
        } else {
            rejected += 1
            byReason[reason, default: 0] += 1
        }
        return reason
    }

    /// How many samples were rejected with this reason code.
    public func reasonCount(_ reason: Int32) -> Int {
        byReason[reason] ?? 0
    }
}
