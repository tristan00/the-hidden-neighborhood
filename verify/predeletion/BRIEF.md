# Brief for reading the pre-deletion sessions

Project: D:\urban_life, a map creator (address in -> neighbourhood map out). The user deleted the old code
because earlier sessions cheated (hardcoding, tuning on holdouts, fabricated data, repair passes, skipped tasks,
claims without evidence). The current build was rebuilt from PLAN.md and LOST_WORK_SINCE_DEC5.md:
- crates/mapmaker/src/concepts/<name>.rs + defs/concepts/<name>.toml (one module + one def per concept)
- crates/mapmaker/src/verify/ (holdouts, street-photo check), crates/viewer (native viewer)
- PLAN.md (rules, results), TASKS.md (inventory; section "L" holds a verdict per LOST_WORK item)

Your input: digests of earlier Claude sessions in D:\urban_life\verify\predeletion\<session>.md (user messages,
assistant text, code written via WRITE/EDIT blocks, commands, short tool results). Read every assigned digest
completely, in chunks (Read with offset/limit). Do not skim or sample. If you could not read something, say so.

Write ONE file, D:\urban_life\verify\predeletion\findings_<LETTER>.md, with these sections:
1. Sessions: per session id, dates, what was being built (versions, crates, pipeline stages), outcome.
2. Techniques: a table, one row per concrete technique of the old map creator (data source, algorithm,
   model, rendering approach, verification method). Columns: technique | what it did concretely (inputs,
   algorithm, key parameters) | evidence | user's reaction | red flags | in current build? | recommendation.
   - evidence: only numbers that appear in tool RESULTS (quote them with timestamp). Assistant prose that
     claims a result without a matching tool result is "claimed only".
   - red flags: hardcoded places/coordinates, constants tuned to a test place, tuning on holdout/verification
     data, made-up objects (cars, traffic), repair/cleanup passes hiding defects, fallbacks without data,
     skipped tasks, tests weakened to pass.
   - in current build?: grep/read the current code under crates/ and defs/ and answer yes/partly/no with the
     file name.
   - recommendation: adopt / already have / reject. The standard is the user's: EVERYTHING from the old code
     and these sessions is included unless there is data-driven evidence (a measured result in a tool result)
     that it is worse. "reject" therefore needs quoted measured evidence that it made the map worse, or that it
     breaks a stated user rule (cheating as listed under red flags, hardcoding a place, tuning on holdouts,
     fabricated objects). Without such evidence the recommendation is "adopt", even if untested.
3. User requirements stated in these sessions that PLAN.md does not contain (quote the user briefly).
4. Failures and dead ends worth not repeating (with evidence).
Do not edit any other file. Do not build or run the map creator. Be concrete; no padding.
When done, reply with the findings path and your top 5 "adopt" candidates in one line each.
