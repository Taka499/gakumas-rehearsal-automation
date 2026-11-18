# Backlog

Ideas parked for later — recorded, not designed or scheduled. Large items need a design pass (`/grill-me`) and an ExecPlan per `docs/PLANS.md` before implementation.

- [ ] Review window session picker: let the review window open any past session, not only the latest one (`src/gui/mod.rs::handle_open_review` only opens `latest_session_path`). Parked from `docs/EXECPLAN_CUSTOM_OCR_MODEL.md` D8. (2026-11-19)
- [ ] Re-read old sessions with the OCR model to surface further historical misreads (including pre-`recovery`-column sessions), feeding adjudicated corrections into `ml/ocr_model/label_overrides.csv`. Parked from `docs/EXECPLAN_CUSTOM_OCR_MODEL.md` D7. (2026-11-19)
