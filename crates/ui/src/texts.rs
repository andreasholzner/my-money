//! Every text the SPA shows, in German and in Norwegian (US-7). Bank texts,
//! payees and account names are shown as they are, never translated.

use my_money_types::{
    DepotMismatch, DocumentType, Filing, Gap, GroupKind, ImportProblem, Kind, Language, Mismatched,
    Misread, Missing, NoPrice, NoPriceReason, Numbers, OtherStatement, Outcome, Period, Place,
    ReadDocument, ReadTransaction, Refusal, StatementChange, Suspect, ThingToDo, TradeLine,
    Unreconciled, Upstream, Version,
};

/// A transaction a check names (US-34): its date, its statement text on one
/// line, if it has one, and its amount.
fn suspected(language: Language, suspect: &Suspect) -> String {
    let mut parts = vec![language.format_date(&suspect.date)];
    if let Some(text) = &suspect.statement_text {
        parts.push(text.lines().collect::<Vec<_>>().join(" "));
    }
    parts.push(language.format_money(suspect.amount.amount, &suspect.amount.currency));
    parts.join(" · ")
}

pub struct Texts {
    pub overview: &'static str,
    pub settings: &'static str,
    pub menu: &'static str,
    pub net_worth: &'static str,
    /// The label of the switch of the reporting currency (US-53).
    pub reporting_currency: &'static str,
    /// The net worth as one total in the reporting currency (US-53).
    pub total: &'static str,
    /// What a total missing currencies says before naming them.
    pub without: &'static str,
    /// Why: their exchange rate could not be had.
    pub rate_missing: &'static str,
    /// The report of income and spending per category (US-50).
    pub spending_report: &'static str,
    pub income: &'static str,
    pub spending: &'static str,
    /// The income less the spending.
    pub income_less_spending: &'static str,
    pub without_category: &'static str,
    /// Before how much of a category's total is only proposed (US-39).
    pub of_it_proposed: &'static str,
    /// After a category's name: what is in it itself, not in one of its
    /// subcategories.
    pub directly: &'static str,
    /// What a total opens (US-51): the transactions behind it, of the
    /// category or line named.
    pub transactions_of: fn(&str) -> String,
    /// Closes the transactions behind a total.
    pub back_to_report: &'static str,
    /// The kinds of period a report covers, beside `month` and `year`.
    pub days: &'static str,
    pub kind_of_period: &'static str,
    pub previous: &'static str,
    pub next: &'static str,
    pub from_day: &'static str,
    pub through_day: &'static str,
    /// How many legs proposed as a transfer the report leaves out (US-47).
    pub proposed_transfers_left_out: fn(u64) -> String,
    pub nothing_in_period: &'static str,
    /// The overview's spending this month, and the monthly average of the
    /// twelve full months before.
    pub spending_this_month: &'static str,
    pub monthly_average: &'static str,
    /// Chosen categories over the years (US-52): the screen, choosing its
    /// categories, the chart's lines and the month or year not over yet.
    pub trends: &'static str,
    pub add_category: &'static str,
    pub remove_named: fn(&str) -> String,
    pub at_most_six: &'static str,
    pub choose_trend_categories: &'static str,
    pub trend_chart: &'static str,
    pub per_month_line: &'static str,
    pub moving_average: &'static str,
    pub not_complete: &'static str,
    pub no_bank: &'static str,
    pub show_closed: &'static str,
    pub hide_closed: &'static str,
    pub closed: &'static str,
    pub loading: &'static str,
    pub failed: &'static str,
    pub search: &'static str,
    pub search_label: &'static str,
    pub jump_to: &'static str,
    pub year: &'static str,
    pub month: &'static str,
    pub newest: &'static str,
    pub whole_year: &'static str,
    pub months: [&'static str; 12],
    pub no_transactions: &'static str,
    pub nothing_found: &'static str,
    pub load_more: &'static str,
    pub parts: &'static str,
    /// The mark of a category taken over from KMyMoney (US-29).
    pub from_kmymoney: &'static str,
    /// The mark of a category set automatically (US-38), and why it was.
    pub automatic: &'static str,
    pub automatic_explained: &'static str,
    /// Why a transfer is marked automatic (US-44).
    pub automatic_transfer_explained: &'static str,
    /// The mark of a proposed category (US-39), and why it was proposed.
    pub proposed: &'static str,
    pub proposed_explained: &'static str,
    /// A transaction's category, named in its details.
    pub category: &'static str,
    pub statement_text: &'static str,
    /// A transaction's payee, set by hand in its details (US-36).
    pub payee: &'static str,
    pub change_payee: &'static str,
    /// Setting a transaction's category (US-41): the button on a line
    /// without one, and the picker's parts.
    pub choose_category: &'static str,
    pub change_category: &'static str,
    pub for_this_payee: &'static str,
    pub most_used: &'static str,
    pub all_categories: &'static str,
    pub search_category: &'static str,
    pub no_category_found: &'static str,
    /// Splitting a transaction into parts (US-42): the buttons that start,
    /// change and undo it, the form's parts, and how the amounts are read.
    pub split: &'static str,
    pub change_split: &'static str,
    pub undo_split: &'static str,
    pub add_part: &'static str,
    pub remove_part: &'static str,
    pub part_amount: &'static str,
    pub part_note: &'static str,
    pub left_for_last: &'static str,
    pub split_explained: &'static str,
    /// The payee screen (US-37), in the menu.
    pub payees: &'static str,
    pub payees_explained: &'static str,
    pub no_payees: &'static str,
    pub filter_payees: &'static str,
    pub payee_transactions: fn(u64) -> String,
    pub rename: &'static str,
    pub merge: &'static str,
    pub merge_into: &'static str,
    pub payee_name_taken: &'static str,
    pub no_such_payee: &'static str,
    /// A generic payee (US-83): its mark, what it means, and marking one or
    /// taking the mark back.
    pub generic: &'static str,
    pub generic_explained: &'static str,
    pub mark_generic: &'static str,
    pub unmark_generic: &'static str,
    /// The category screen (US-43), in the menu: the tree, each category's
    /// form with both names and where it is, merging and deleting.
    pub categories: &'static str,
    pub categories_explained: &'static str,
    pub no_categories: &'static str,
    pub new_category: &'static str,
    pub add_subcategory: &'static str,
    pub change: &'static str,
    pub name_de: &'static str,
    pub name_no: &'static str,
    pub under: &'static str,
    pub at_the_top: &'static str,
    pub category_name_taken: &'static str,
    pub category_under_itself: &'static str,
    pub both_names: &'static str,
    pub confirm_delete_category: &'static str,
    pub left_without_category: fn(u64) -> String,
    /// The mark of a payee that is an intermediary, the statement text
    /// naming no party behind it (US-36), and what it means.
    pub intermediary: &'static str,
    pub intermediary_explained: &'static str,
    pub splits: &'static str,
    pub transfer_with: &'static str,
    pub other_side: &'static str,
    pub balance: &'static str,
    pub things_to_do: &'static str,
    pub nothing_to_do: &'static str,
    pub dismiss: &'static str,
    /// The backup's line when none has been confirmed (US-12), and the
    /// settings' sentence then.
    pub no_backup_yet: &'static str,
    /// The backup's line: how many days ago the last one was confirmed.
    pub backup_days_ago: fn(i64) -> String,
    pub api_key: &'static str,
    pub api_key_explained: &'static str,
    pub no_api_key: &'static str,
    /// Followed by the moment it was made.
    pub api_key_made: &'static str,
    pub make_api_key: &'static str,
    /// Followed by the moment it was confirmed.
    pub backup_confirmed: &'static str,
    pub log_out_everywhere: &'static str,
    /// The line when the server runs another version: tapping it reloads
    /// (US-77).
    pub new_version: &'static str,
    /// The deploy's line: how many commits are not deployed (US-78).
    pub not_deployed: fn(u64) -> String,
    pub version: &'static str,
    /// Followed by the app's version in the browser (US-77).
    pub app_version: &'static str,
    /// Followed by the version the server runs (US-78).
    pub deployed_version: &'static str,
    /// A version, short, before its date.
    pub of: &'static str,
    pub unknown_version: &'static str,
    /// How the deployed version compares to the default branch (US-78).
    pub upstream_same: &'static str,
    pub upstream_newer: &'static str,
    pub upstream_behind: fn(u64) -> String,
    pub upstream_not_on_github: &'static str,
    pub upstream_unknown: &'static str,
    /// The account's number on its page, before it (US-18).
    pub account_number: &'static str,
    pub no_account_number: &'static str,
    /// The upload screen and the menu's way there (US-17).
    pub upload: &'static str,
    pub upload_explained: &'static str,
    pub choose_files: &'static str,
    /// While a batch is sent: how many files.
    pub sending: fn(u32) -> String,
    /// How many megabytes of how many have gone out.
    pub sent_of: fn(String, String) -> String,
    /// Once sent, while the server reads and files them.
    pub filing: fn(u32) -> String,
    pub upload_failed: &'static str,
    pub filed: &'static str,
    /// Followed by the name of the file already in the archive.
    pub already_there_as: &'static str,
    pub refused: &'static str,
    pub not_pdf: &'static str,
    /// A file in an uploaded zip that is not a PDF (US-91).
    pub not_pdf_in_zip: &'static str,
    /// A zip in an uploaded zip (US-91).
    pub zip_in_zip: &'static str,
    /// A zip, or a file in one, that cannot be read (US-91).
    pub broken_zip: &'static str,
    pub not_recognized: &'static str,
    pub not_stored: &'static str,
    /// A file kept in the list to file (US-19), at the start of its line,
    /// and after one already there.
    pub to_file: &'static str,
    pub to_file_after: &'static str,
    /// After what the app read of a statement whose number no account has.
    pub no_account_with_number: &'static str,
    /// The line of the things to do: how many documents wait.
    pub documents_to_file: fn(u64) -> String,
    /// The list to file, and the upload screen's way there.
    pub to_file_title: &'static str,
    pub to_file_explained: &'static str,
    pub go_to_file: &'static str,
    pub nothing_to_file: &'static str,
    /// Followed by the moment it was uploaded.
    pub uploaded: &'static str,
    pub open_pdf: &'static str,
    /// Followed by how it was filed by hand, under an account gone since.
    pub was_filed: &'static str,
    pub bank: &'static str,
    pub new_bank: &'static str,
    pub new_bank_name: &'static str,
    pub account: &'static str,
    pub no_account_choice: &'static str,
    pub kind: &'static str,
    pub statement: &'static str,
    pub bank_document: &'static str,
    /// What a bank document is about (US-21), and the name of each type,
    /// in the order of [`DocumentType::ALL`].
    pub document_type: &'static str,
    pub document_types: [&'static str; 8],
    pub date: &'static str,
    /// A statement's period: from, left empty for an account's first, and
    /// to.
    pub period_from: &'static str,
    pub period_to: &'static str,
    pub file_it: &'static str,
    /// Documents ticked to file together (US-90): the tick of one, of all,
    /// the heading of the form with how many, how each is dated, and those
    /// left as their names give no date.
    pub tick: &'static str,
    pub tick_all: &'static str,
    pub file_ticked: fn(usize) -> String,
    pub dated_by_name: &'static str,
    pub not_dated: fn(&[String]) -> String,
    pub delete: &'static str,
    pub confirm_delete: &'static str,
    /// For a statement whose number no account has: the two ways to file it.
    pub existing_account: &'static str,
    pub new_account: &'static str,
    pub new_account_name: &'static str,
    pub name_taken: &'static str,
    pub no_opening_balance: &'static str,
    pub filing_failed: &'static str,
    /// The accounts proposed for a statement (US-92): a new account and a
    /// new depot, each with its fields, and one the ledger has, named.
    pub proposed_account: &'static str,
    pub proposed_depot: &'static str,
    pub existing_taken: fn(&str) -> String,
    pub currency: &'static str,
    pub new_depot_name: &'static str,
    pub depot_number: &'static str,
    pub not_an_amount: &'static str,
    pub not_its_number: &'static str,
    /// The period of a first statement, which has no start: until its end.
    pub until: &'static str,
    /// The statement archive (US-20) and the menu's way there.
    pub archive: &'static str,
    pub archive_empty: &'static str,
    /// How many documents an account has in the archive.
    pub documents: fn(usize) -> String,
    /// A bank's documents that concern no account: where they are filed,
    /// and their heading in the archive.
    pub general_documents: &'static str,
    /// The archive opened at an account that has no documents in it.
    pub no_documents_for_account: &'static str,
    /// An account's page, leading to its documents.
    pub documents_in_archive: &'static str,
    /// A document opened: where it is filed, and who filed it.
    pub filed_under: &'static str,
    pub recognized_by_app: &'static str,
    pub filed_by_hand: &'static str,
    /// Followed by the name of the file as it was uploaded.
    pub uploaded_as: &'static str,
    pub back_to_archive: &'static str,
    /// Refiling a filed document (US-22): the form's heading, sending it
    /// back to the list, and what it says once refiled.
    pub refile: &'static str,
    pub back_to_list: &'static str,
    pub refiled: &'static str,
    /// A statement the app recognized: why it is not refiled.
    pub read_from_document: &'static str,
    /// Correcting an account's number on its page (US-22).
    pub change_number: &'static str,
    pub number_explained: &'static str,
    /// Renaming an account on its page (US-92).
    pub account_name: &'static str,
    pub name_empty: &'static str,
    /// The depot whose cash account an account is (US-92), or none.
    pub depot_of_account: &'static str,
    pub no_depot: &'static str,
    /// An account whose statements are not imported (US-80): the switch on
    /// its page, what it means, its closing date, its result and the
    /// category of all results; and a row derived.
    pub without_statements: &'static str,
    pub without_statements_explained: &'static str,
    pub closing_date: &'static str,
    pub closing_date_explained: &'static str,
    pub result: &'static str,
    pub result_category: &'static str,
    pub choose_result_category: &'static str,
    pub derived: &'static str,
    pub derived_explained: &'static str,
    pub save: &'static str,
    pub cancel: &'static str,
    /// The account, named, that has the number already.
    pub number_taken: fn(&str) -> String,
    pub not_saved: &'static str,
    /// A statement imported (US-23): how many transactions it added.
    pub imported: fn(u64) -> String,
    /// A statement filed but not imported, at the start of its line.
    pub not_imported: &'static str,
    /// Why a statement was not imported: its layout, or a line, followed by
    /// the line.
    pub import_layout: &'static str,
    pub import_line: &'static str,
    /// A statement set aside (US-27): replaced by a later one covering its
    /// period, or overlapping another in part; each followed by the other's
    /// period.
    pub replaced_by: &'static str,
    pub overlaps: &'static str,
    /// The line of the things to do: how many statements are not imported.
    pub statements_not_imported: fn(u64) -> String,
    /// The list of statements not imported, and the upload screen's way
    /// there.
    pub not_imported_title: &'static str,
    pub not_imported_explained: &'static str,
    pub nothing_not_imported: &'static str,
    pub go_to_not_imported: &'static str,
    /// Statements most likely missing (US-30): the line of the things to
    /// do, by how many; the screen; each gap's numbers skipped, after
    /// "Nr."; an overdue statement, before the first day none covers; how
    /// many statements a gap is.
    pub statements_missing: fn(u64) -> String,
    pub missing_title: &'static str,
    pub missing_explained: &'static str,
    pub nothing_missing: &'static str,
    pub number_short: &'static str,
    pub none_since: &'static str,
    pub statements: fn(u64) -> String,
    /// Reading statements again (US-28): the line of the things to do, by
    /// the banks whose recognizer or importer changed and how many
    /// statements; the screen; what changed of each statement.
    pub statements_to_read_again: fn(&str, u64) -> String,
    pub read_again_title: &'static str,
    pub read_again_explained: &'static str,
    pub read_again_button: &'static str,
    pub reading_again: &'static str,
    pub read_again_failed: &'static str,
    pub nothing_to_read_again: &'static str,
    pub nothing_changed: &'static str,
    pub all_read_again: &'static str,
    pub no_longer_recognized: &'static str,
    pub filed_before: &'static str,
    pub waited_to_file: &'static str,
    pub now_imported: &'static str,
    pub no_longer_imported: &'static str,
    pub transaction_added: &'static str,
    pub transaction_gone: &'static str,
    pub transaction_corrected: &'static str,
    pub had: &'static str,
    pub field_date: &'static str,
    pub field_amount: &'static str,
    pub field_text: &'static str,
    pub field_details: &'static str,
    /// What a statement prints of a transaction besides (US-23).
    pub date_of_use: &'static str,
    pub value_date: &'static str,
    pub other_party: &'static str,
    pub transaction_kind: &'static str,
    pub bank_category: &'static str,
    pub reference: &'static str,
    pub original_amount: &'static str,
    pub exchange_rate: &'static str,
    pub card_fee: &'static str,
    pub archive_reference: &'static str,
    /// What an importer read of a statement, in the archive.
    pub statement_number: &'static str,
    pub opening_balance: &'static str,
    pub closing_balance: &'static str,
    pub imported_transactions: &'static str,
    pub read_by: &'static str,
    /// A statement that fails the completeness check (US-31), before the
    /// difference.
    pub does_not_add_up: &'static str,
    /// A statement whose opening balance is not the previous one's closing
    /// balance (US-32), followed by the previous one's period; and the
    /// difference after it.
    pub not_closing_balance_of: &'static str,
    pub difference: &'static str,
    /// The first statement whose balance on 31.12.2024 is not KMyMoney's
    /// (US-33), before the difference.
    pub not_kmymoneys_balance: &'static str,
    /// A security whose trades a month of a depot do not add up to the
    /// change in its units (US-82), after its name, before the difference;
    /// the unit; how many of its trades have no units, by how many.
    pub unreconciled: &'static str,
    pub units: &'static str,
    /// After units worked out from the change the statements print, not
    /// read from a notice.
    pub worked_out: &'static str,
    pub without_units: fn(u64) -> String,
    /// Flagged statements (US-34): the line of the things to do, by how
    /// many; the screen; the likely reasons, each before what it names;
    /// accepting a failed check with a reason, and taking that back; a
    /// transaction whose statement does not add up, on its line and in its
    /// details; the account page's list.
    pub statements_flagged: fn(u64) -> String,
    pub flagged_title: &'static str,
    pub flagged_explained: &'static str,
    pub nothing_flagged: &'static str,
    pub likely_wrong_sign: &'static str,
    pub likely_read_twice: &'static str,
    pub likely_not_read: &'static str,
    pub likely_missing: &'static str,
    pub likely_overlap: &'static str,
    pub likely_in_kmymoney: &'static str,
    pub accepted: &'static str,
    pub accept: &'static str,
    pub accept_reason: &'static str,
    pub accept_example: &'static str,
    pub take_back: &'static str,
    pub cannot_accept: &'static str,
    pub possibly_changing: &'static str,
    pub possibly_changing_explained: &'static str,
    pub flagged_on_account: &'static str,
    /// Documents of a depot saying what the ledger does not hold (US-94):
    /// the line of the things to do, by how many; the heading and the
    /// explanation on the flagged statements' screen; the words of a line,
    /// as [`Texts::depot_mismatch`] puts them together.
    pub depot_mismatches: fn(u64) -> String,
    pub depot_mismatches_title: &'static str,
    pub depot_mismatches_explained: &'static str,
    pub by_document: &'static str,
    pub in_depot: &'static str,
    pub cash_by_document: &'static str,
    pub no_cash_account: &'static str,
    /// A sale's gain as its notice prints it, as the ledger works it out
    /// (US-57); the difference is [`Texts::difference`].
    pub gain_by_document: &'static str,
    pub gain_computed: &'static str,
    /// The transactions to review (US-40): the line of the things to do,
    /// by how many; the screen, also in the menu; a group's proposal
    /// confirmed, by its category and for how many; a group of no payee;
    /// a payee whose last transaction was split; the account page's
    /// filter for the automatic categories.
    pub to_review: fn(u64) -> String,
    pub review_title: &'static str,
    pub review_explained: &'static str,
    pub nothing_to_review: &'static str,
    pub confirm: fn(&str, usize) -> String,
    /// The line when exchange rates could not be fetched, so transfers
    /// between currencies wait (US-46).
    pub no_exchange_rate: &'static str,
    /// The line of the securities whose prices could not be fetched online
    /// (US-59), before them, and why for each.
    pub no_prices: &'static str,
    pub no_price_reason: fn(NoPriceReason) -> &'static str,
    pub no_payee: &'static str,
    pub split_last_time: &'static str,
    pub only_automatic: &'static str,
    /// Reviewing transfers (US-47): the line of the things to do, by how
    /// many; the screen of the proposed transfers, a leg's candidates, one
    /// confirmed or all rejected; in the review list, a transaction set to
    /// a transfer to an account, and on its line, its other leg missing; in
    /// a transaction's details, undoing its transfer, or joining it with
    /// another into one, and when none fits.
    pub proposed_transfers: fn(u64) -> String,
    pub transfers_title: &'static str,
    pub transfers_explained: &'static str,
    pub nothing_proposed: &'static str,
    pub candidates: &'static str,
    pub confirm_transfer: &'static str,
    pub not_a_transfer: &'static str,
    pub transfer_to: &'static str,
    pub other_leg_missing: &'static str,
    pub transfer: &'static str,
    pub undo_transfer: &'static str,
    pub join_transfer: &'static str,
    pub no_candidates: &'static str,
    /// Open transfers (US-48): the line of the things to do, by how many
    /// are older than two weeks; the screen of the open transfers, the
    /// account each one's other leg is to be found on, and one marked old.
    pub open_transfers: fn(u64) -> String,
    pub open_transfers_title: &'static str,
    pub open_transfers_explained: &'static str,
    pub nothing_open: &'static str,
    pub other_leg_on: &'static str,
    pub older_than_two_weeks: &'static str,
    /// The table of all securities (US-61): its title, its columns, the
    /// switch of the sold securities, a security without a price, the
    /// totals, and where a price came from.
    pub securities: &'static str,
    pub security: &'static str,
    pub units_held: &'static str,
    pub cost_basis: &'static str,
    pub price: &'static str,
    pub value: &'static str,
    pub unrealized_gain: &'static str,
    pub realized_gain: &'static str,
    pub distributions: &'static str,
    pub total_gain: &'static str,
    pub show_sold: &'static str,
    pub hide_sold: &'static str,
    pub sold: &'static str,
    pub no_price: &'static str,
    pub no_securities: &'static str,
    pub depot_total: &'static str,
    pub all_depots: &'static str,
    pub price_from_history: &'static str,
    pub price_from_document: &'static str,
    pub price_fetched: &'static str,
    pub price_entered: &'static str,
    pub open_security: &'static str,
    pub latest_price: &'static str,
    pub entered_prices: &'static str,
    pub entered_prices_hint: &'static str,
    pub day: &'static str,
    pub price_in: &'static str,
    pub enter_price: &'static str,
    pub counts: &'static str,
    pub does_not_count: &'static str,
    pub remove: &'static str,
    pub no_entered_prices: &'static str,
    /// The securities as a graph (US-62): the switch between table and
    /// graph, the choice of a depot or security and of the range, the
    /// chart and its lines.
    pub kind_of_view: &'static str,
    pub table_view: &'static str,
    pub graph_view: &'static str,
    pub narrow_to: &'static str,
    pub graph_range: &'static str,
    pub one_year: &'static str,
    pub five_years: &'static str,
    pub all_years: &'static str,
    pub securities_chart: &'static str,
    pub price_invalid: &'static str,
    pub day_invalid: &'static str,
}

const GERMAN: Texts = Texts {
    overview: "Übersicht",
    settings: "Einstellungen",
    menu: "Menü",
    net_worth: "Vermögen",
    reporting_currency: "Währung",
    total: "Gesamt",
    without: "Ohne",
    rate_missing: "kein Wechselkurs von Norges Bank",
    spending_report: "Einnahmen und Ausgaben",
    income: "Einnahmen",
    spending: "Ausgaben",
    income_less_spending: "Differenz",
    without_category: "Ohne Kategorie",
    of_it_proposed: "davon vorgeschlagen",
    directly: "direkt",
    transactions_of: |name| format!("Buchungen: {name}"),
    back_to_report: "Zurück zum Bericht",
    days: "Zeitraum",
    kind_of_period: "Zeitraum wählen",
    previous: "Zurück",
    next: "Weiter",
    from_day: "Vom",
    through_day: "Bis",
    proposed_transfers_left_out: |legs| match legs {
        1 => "1 Kontobewegung ist als Umbuchung vorgeschlagen und nicht mitgezählt.".to_string(),
        n => format!("{n} Kontobewegungen sind als Umbuchung vorgeschlagen und nicht mitgezählt."),
    },
    nothing_in_period: "Keine Einnahmen und Ausgaben in diesem Zeitraum.",
    spending_this_month: "Ausgaben diesen Monat",
    monthly_average: "Monatsdurchschnitt der 12 Monate davor",
    trends: "Entwicklung der Kategorien",
    add_category: "Kategorie hinzufügen …",
    remove_named: |name| format!("{name} entfernen"),
    at_most_six: "Höchstens sechs Kategorien: entferne eine, um eine andere zu wählen.",
    choose_trend_categories: "Wähle bis zu sechs Kategorien, um ihre Entwicklung zu sehen.",
    trend_chart: "Entwicklung als Diagramm",
    per_month_line: "je Monat",
    moving_average: "gleitender Durchschnitt über 12 Monate",
    not_complete: "noch nicht abgeschlossen",
    no_bank: "Ohne Bank",
    show_closed: "Aufgelöste Konten zeigen",
    hide_closed: "Aufgelöste Konten ausblenden",
    closed: "aufgelöst",
    loading: "Wird geladen …",
    failed: "Konnte nicht geladen werden.",
    search: "Empfänger, Buchungstext oder Betrag",
    search_label: "Suchen",
    jump_to: "Springen zu",
    year: "Jahr",
    month: "Monat",
    newest: "Neueste",
    whole_year: "ganzes Jahr",
    months: [
        "Januar",
        "Februar",
        "März",
        "April",
        "Mai",
        "Juni",
        "Juli",
        "August",
        "September",
        "Oktober",
        "November",
        "Dezember",
    ],
    no_transactions: "Keine Buchungen.",
    nothing_found: "Nichts gefunden.",
    load_more: "Mehr laden",
    parts: "Teile",
    from_kmymoney: "aus KMyMoney",
    automatic: "automatisch",
    automatic_explained: "Der Empfänger hatte bisher immer diese Kategorie.",
    automatic_transfer_explained: "Beide Seiten aus den Kontoauszügen zugeordnet: nichts sonst passte.",
    proposed: "vorgeschlagen",
    proposed_explained: "Der Empfänger hatte diese Kategorie bisher am häufigsten; noch nicht bestätigt.",
    category: "Kategorie",
    statement_text: "Buchungstext",
    payee: "Empfänger",
    change_payee: "Empfänger ändern",
    choose_category: "Kategorie wählen",
    change_category: "Kategorie ändern",
    for_this_payee: "Für diesen Empfänger",
    most_used: "Am häufigsten",
    all_categories: "Alle Kategorien",
    search_category: "Kategorie suchen",
    no_category_found: "Keine Kategorie gefunden.",
    split: "Aufteilen",
    change_split: "Aufteilung ändern",
    undo_split: "Aufteilung aufheben",
    add_part: "Teil hinzufügen",
    remove_part: "Teil entfernen",
    part_amount: "Betrag",
    part_note: "Notiz",
    left_for_last: "Rest",
    split_explained: "Ein Betrag ohne Vorzeichen geht in die Richtung der Buchung. Der letzte Teil erhält, was übrig bleibt.",
    payees: "Empfänger",
    payees_explained: "Umbenennen ändert den Namen an allen Buchungen des Empfängers, auch denen aus KMyMoney. Zusammenführen legt einen Empfänger in einen anderen: Seine Buchungen und die Buchungstexte, die zu ihm führten, gehören dann dem verbleibenden, auch bei später importierten Buchungen.",
    no_payees: "Keine Empfänger.",
    filter_payees: "Empfänger suchen",
    payee_transactions: |transactions| match transactions {
        1 => "1 Buchung".to_string(),
        n => format!("{n} Buchungen"),
    },
    rename: "Umbenennen",
    merge: "Zusammenführen",
    merge_into: "Zusammenführen mit",
    payee_name_taken: "Einen Empfänger dieses Namens gibt es schon; führe die beiden zusammen.",
    no_such_payee: "Einen Empfänger dieses Namens gibt es nicht.",
    generic: "Sammelempfänger",
    generic_explained: "Ein Sammelempfänger wie „Supermarked“ fasst viele Geschäfte zusammen: Was KMyMoney für ihn lernte, gilt nicht, und importierte Buchungen erhalten den Empfänger aus ihrem Buchungstext. Die Buchungen aus KMyMoney behalten ihn. Ein Sammelempfänger wird nicht zusammengeführt.",
    mark_generic: "Als Sammelempfänger markieren",
    unmark_generic: "Kein Sammelempfänger",
    categories: "Kategorien",
    categories_explained: "Jede Kategorie hat einen deutschen und einen norwegischen Namen und steht ganz oben oder unter einer anderen, beliebig tief. Verschoben nimmt sie ihre Unterkategorien mit. Zusammenführen legt eine Kategorie in eine andere: Ihre Buchungen, auch die aus KMyMoney, und was daraus für die Empfänger gelernt wurde, gehören dann der verbleibenden.",
    no_categories: "Keine Kategorien.",
    new_category: "Neue Kategorie",
    add_subcategory: "Unterkategorie",
    change: "Ändern",
    name_de: "Deutscher Name",
    name_no: "Norwegischer Name",
    under: "Unter",
    at_the_top: "Ganz oben",
    category_name_taken: "Dort gibt es schon eine Kategorie dieses Namens.",
    category_under_itself: "Eine Kategorie kann nicht unter sich selbst oder einer ihrer Unterkategorien stehen.",
    both_names: "Eine Kategorie braucht einen deutschen und einen norwegischen Namen.",
    confirm_delete_category: "Diese Kategorie löschen?",
    left_without_category: |transactions| match transactions {
        0 => "Keine Buchung hat diese Kategorie.".to_string(),
        1 => "1 Buchung bleibt ohne Kategorie; ab 2025 kommt sie in die Liste zum Prüfen."
            .to_string(),
        n => format!(
            "{n} Buchungen bleiben ohne Kategorie; die ab 2025 kommen in die Liste zum Prüfen."
        ),
    },
    intermediary: "Vermittler",
    intermediary_explained: "Der Buchungstext nennt nicht, wer dahinter steht.",
    splits: "Aufteilung",
    transfer_with: "Umbuchung mit",
    other_side: "Gegenseite",
    balance: "Saldo",
    things_to_do: "Zu erledigen",
    nothing_to_do: "Nichts zu erledigen.",
    dismiss: "Ausblenden",
    no_backup_yet: "Noch keine Sicherung bestätigt",
    backup_days_ago: |days| format!("Letzte Sicherung vor {days} Tagen"),
    api_key: "API-Schlüssel",
    api_key_explained: "Mit dem API-Schlüssel holt das Sicherungsprogramm auf dem Notebook die Sicherung ab, ohne Anmeldung. Er öffnet nichts anderes. Ein neuer API-Schlüssel beendet den alten.",
    no_api_key: "Kein API-Schlüssel vorhanden.",
    api_key_made: "API-Schlüssel erstellt am",
    make_api_key: "Neuen API-Schlüssel erstellen",
    backup_confirmed: "Letzte Sicherung bestätigt am",
    log_out_everywhere: "Auf allen Geräten abmelden",
    new_version: "Neue Version da: neu laden",
    not_deployed: |commits| match commits {
        1 => "1 Commit nicht deployt".to_string(),
        n => format!("{n} Commits nicht deployt"),
    },
    version: "Version",
    app_version: "Diese App:",
    deployed_version: "Auf dem Server:",
    of: "vom",
    unknown_version: "unbekannt",
    upstream_same: "Gleich wie der Standard-Branch auf GitHub.",
    upstream_newer: "Neuer als der Standard-Branch auf GitHub.",
    upstream_behind: |commits| match commits {
        1 => "1 Commit hinter dem Standard-Branch auf GitHub.".to_string(),
        n => format!("{n} Commits hinter dem Standard-Branch auf GitHub."),
    },
    upstream_not_on_github: "Der Commit ist nicht auf GitHub.",
    upstream_unknown: "GitHub konnte nicht gefragt werden.",
    account_number: "Kontonummer",
    no_account_number: "Keine Kontonummer",
    upload: "Dokumente hochladen",
    upload_explained: "Mehrere PDFs oder Zips auf einmal auswählen: Jeder Kontoauszug wird erkannt und unter seinem Konto abgelegt, jede PDF in einer Zip wie für sich hochgeladen.",
    choose_files: "PDFs oder Zips auswählen",
    sending: |files| format!("{} werden hochgeladen …", files_de(files)),
    sent_of: |sent, total| format!("{sent} von {total} MB"),
    filing: |files| format!("{} werden erkannt und abgelegt …", files_de(files)),
    upload_failed: "Das Hochladen ist fehlgeschlagen.",
    filed: "Abgelegt",
    already_there_as: "Schon vorhanden als",
    refused: "Abgelehnt",
    not_pdf: "keine PDF",
    not_pdf_in_zip: "keine PDF, nicht gelesen",
    zip_in_zip: "eine Zip in der Zip, nicht gelesen",
    broken_zip: "nicht lesbar, nicht gelesen",
    not_recognized: "nicht erkannt",
    not_stored: "nicht gespeichert, bitte noch einmal hochladen",
    to_file: "Zum Ablegen",
    to_file_after: "zum Ablegen",
    no_account_with_number: "kein Konto mit dieser Nummer",
    documents_to_file: |documents| match documents {
        1 => "1 Dokument abzulegen".to_string(),
        n => format!("{n} Dokumente abzulegen"),
    },
    to_file_title: "Abzulegende Dokumente",
    to_file_explained: "Diese Dokumente konnte die App nicht selbst ablegen. Abgelegt sind sie im Archiv; von Hand abgelegte Kontoauszüge werden nicht importiert.",
    go_to_file: "Zu den abzulegenden Dokumenten",
    nothing_to_file: "Nichts abzulegen.",
    uploaded: "Hochgeladen am",
    open_pdf: "PDF öffnen",
    was_filed: "Abgelegt war es unter",
    bank: "Bank",
    new_bank: "Neue Bank …",
    new_bank_name: "Name der neuen Bank",
    account: "Konto",
    no_account_choice: "Kein Konto",
    kind: "Art",
    statement: "Kontoauszug",
    bank_document: "Bankdokument",
    document_type: "Dokumentart",
    document_types: [
        "Steuerbescheinigung",
        "Entgeltaufstellung",
        "Depotbericht",
        "Buchungsmitteilung",
        "Zinsänderung",
        "Vertragsänderung",
        "Bedingungen",
        "Brief",
    ],
    date: "Datum",
    period_from: "Von (leer beim ersten Kontoauszug)",
    period_to: "Bis",
    file_it: "Ablegen",
    tick: "Auswählen",
    tick_all: "Alle auswählen",
    file_ticked: |n| match n {
        1 => "1 ausgewähltes Dokument ablegen".to_string(),
        n => format!("{n} ausgewählte Dokumente ablegen"),
    },
    dated_by_name: "Jedes wird nach dem Datum in seinem Dateinamen datiert; ein Kontoauszug endet an diesem Tag.",
    not_dated: |files| {
        format!(
            "Nicht abgelegt, da ihr Dateiname kein Datum hat: {}",
            files.join(", ")
        )
    },
    delete: "Löschen",
    confirm_delete: "Dieses Dokument löschen?",
    existing_account: "Unter einem vorhandenen Konto, das diese Nummer bekommt",
    new_account: "Unter einem neuen Konto",
    new_account_name: "Name des neuen Kontos",
    name_taken: "Ein Konto mit diesem Namen gibt es schon.",
    no_opening_balance: "Der Anfangssaldo des Kontoauszugs konnte nicht gelesen werden.",
    filing_failed: "Konnte nicht abgelegt werden.",
    proposed_account: "Neues Konto",
    proposed_depot: "Neues Depot",
    existing_taken: |name| format!("Vorhanden: {name}"),
    currency: "Währung",
    new_depot_name: "Name des neuen Depots",
    depot_number: "Depotnummer",
    not_an_amount: "Der Anfangssaldo ist kein Betrag.",
    not_its_number: "Mit dieser Nummer würde der Kontoauszug nicht unter dem Konto abgelegt.",
    until: "bis",
    archive: "Archiv",
    archive_empty: "Das Archiv ist leer.",
    documents: |documents| match documents {
        1 => "1 Dokument".to_string(),
        n => format!("{n} Dokumente"),
    },
    general_documents: "Allgemeine Dokumente",
    no_documents_for_account: "Dieses Konto hat keine Dokumente im Archiv.",
    documents_in_archive: "Dokumente im Archiv",
    filed_under: "Abgelegt unter",
    recognized_by_app: "Von der App erkannt und abgelegt.",
    filed_by_hand: "Von Hand abgelegt.",
    uploaded_as: "Hochgeladen als",
    back_to_archive: "Zum Archiv",
    refile: "Neu ablegen",
    back_to_list: "Zurück zu den abzulegenden Dokumenten",
    refiled: "Neu abgelegt.",
    read_from_document: "Die App hat die Ablage aus dem Kontoauszug gelesen; von Hand wird sie nicht geändert.",
    change_number: "Nummer ändern",
    account_name: "Name",
    name_empty: "Ein Konto braucht einen Namen.",
    depot_of_account: "Verrechnungskonto des Depots",
    no_depot: "Keines",
    number_explained: "Kontoauszüge, die die App erkennt, werden unter dem Konto mit ihrer Nummer abgelegt.",
    without_statements: "Kontoauszüge werden nicht importiert",
    without_statements_explained: "Umbuchungen von und zu diesem Konto werden aus dem Kontoauszug des anderen Kontos auch hier gebucht.",
    closing_date: "Aufgelöst am",
    closing_date_explained: "Leer: am Tag der letzten Umbuchung vom Konto.",
    result: "Ergebnis bei Auflösung",
    result_category: "Kategorie aller Ergebnisse",
    choose_result_category: "Kategorie wählen",
    derived: "abgeleitet",
    derived_explained: "Aus dem Kontoauszug des anderen Kontos abgeleitet, nicht importiert.",
    save: "Speichern",
    cancel: "Abbrechen",
    number_taken: |account| format!("Das Konto {account} hat diese Nummer schon."),
    not_saved: "Konnte nicht gespeichert werden.",
    imported: |transactions| match transactions {
        1 => "1 Buchung importiert".to_string(),
        n => format!("{n} Buchungen importiert"),
    },
    not_imported: "Abgelegt, nicht importiert",
    import_layout: "Aufbau des Kontoauszugs unbekannt",
    import_line: "Zeile nicht verstanden:",
    replaced_by: "ersetzt durch den Kontoauszug",
    overlaps: "überschneidet sich mit dem Kontoauszug",
    statements_not_imported: |statements| match statements {
        1 => "1 Kontoauszug nicht importiert".to_string(),
        n => format!("{n} Kontoauszüge nicht importiert"),
    },
    not_imported_title: "Nicht importierte Kontoauszüge",
    not_imported_explained: "Diese Kontoauszüge sind im Archiv abgelegt, aber ihre Buchungen konnte die App nicht vollständig lesen, oder ihr Zeitraum überschneidet sich teilweise mit dem eines importierten Kontoauszugs; deshalb ist keine davon importiert. Sie werden wieder gelesen, sobald die App sie lesen kann.",
    nothing_not_imported: "Alle Kontoauszüge sind importiert.",
    go_to_not_imported: "Zu den nicht importierten Kontoauszügen",
    statements_missing: |statements| match statements {
        1 => "1 Kontoauszug fehlt wahrscheinlich".to_string(),
        n => format!("{n} Kontoauszüge fehlen wahrscheinlich"),
    },
    missing_title: "Fehlende Kontoauszüge",
    missing_explained: "Diese Kontoauszüge sind wahrscheinlich noch nicht hochgeladen: Zwischen zwei Kontoauszügen eines Kontos fehlen Tage oder Nummern, oder der letzte endete länger zurück, als es bei dem Konto üblich ist, und zwei Wochen. Es zählt die Zeit ab dem 1.1.2025.",
    nothing_missing: "Es fehlt kein Kontoauszug.",
    number_short: "Nr.",
    none_since: "keiner seit",
    statements: |statements| match statements {
        1 => "1 Kontoauszug".to_string(),
        n => format!("{n} Kontoauszüge"),
    },
    statements_to_read_again: |banks, statements| match statements {
        1 => format!("{banks} besser gelesen: 1 Kontoauszug neu zu lesen"),
        n => format!("{banks} besser gelesen: {n} Kontoauszüge neu zu lesen"),
    },
    read_again_title: "Kontoauszüge neu lesen",
    read_again_explained: "Die App liest Kontoauszüge dieser Banken jetzt besser. Neu gelesen werden Daten, Beträge und Texte zu dem, was der Kontoauszug sagt; Kategorie und Empfänger bleiben an jeder Buchung, die es noch gibt.",
    read_again_button: "Alle neu lesen",
    reading_again: "Wird neu gelesen …",
    read_again_failed: "Das neue Lesen ist fehlgeschlagen.",
    nothing_to_read_again: "Kein Kontoauszug ist neu zu lesen.",
    nothing_changed: "Alle neu gelesen; keiner hat sich geändert.",
    all_read_again: "Alle neu gelesen. Geändert haben sich:",
    no_longer_recognized: "Nicht mehr erkannt, wartet in der Liste zum Ablegen",
    filed_before: "Vorher abgelegt als",
    waited_to_file: "Wartete vorher in der Liste zum Ablegen",
    now_imported: "Jetzt importiert",
    no_longer_imported: "Nicht mehr importiert",
    transaction_added: "Neu",
    transaction_gone: "Entfällt",
    transaction_corrected: "Korrigiert",
    had: "hatte",
    field_date: "Datum",
    field_amount: "Betrag",
    field_text: "Text",
    field_details: "Details",
    date_of_use: "Kartenzahlung am",
    value_date: "Wertstellung",
    other_party: "Zahlungspartner",
    transaction_kind: "Buchungsart",
    bank_category: "Kategorie der Bank",
    reference: "Referenz",
    original_amount: "Originalbetrag",
    exchange_rate: "Wechselkurs",
    card_fee: "Kartengebühr",
    archive_reference: "Archivreferenz der Bank",
    statement_number: "Auszugsnummer",
    opening_balance: "Anfangssaldo",
    closing_balance: "Endsaldo",
    imported_transactions: "Importierte Buchungen",
    read_by: "Gelesen von",
    does_not_add_up: "Anfangssaldo und Buchungen ergeben nicht den Endsaldo, Differenz",
    not_closing_balance_of: "Anfangssaldo ist nicht der Endsaldo des Kontoauszugs",
    difference: "Differenz",
    not_kmymoneys_balance: "Passt nicht zum Saldo aus KMyMoney am 31.12.2024, Differenz",
    unreconciled: "Käufe und Verkäufe des Monats ergeben nicht den Bestand im Depot, Differenz",
    units: "Stück",
    worked_out: "errechnet",
    without_units: |trades| match trades {
        1 => "1 Geschäft ohne Stückzahl".to_string(),
        n => format!("{n} Geschäfte ohne Stückzahl"),
    },
    statements_flagged: |statements| match statements {
        1 => "1 Kontoauszug markiert".to_string(),
        n => format!("{n} Kontoauszüge markiert"),
    },
    flagged_title: "Markierte Kontoauszüge",
    flagged_explained: "Diese Kontoauszüge sind importiert, bestehen aber eine Prüfung nicht: Ihre Buchungen ergeben nicht den Endsaldo, ihr Anfangssaldo ist nicht der Endsaldo des vorigen, oder der erste passt nicht zum Saldo aus KMyMoney. Die Markierung verschwindet von selbst, sobald die Prüfung besteht. Was nichts beheben kann, lässt sich beim Kontoauszug mit einem Grund akzeptieren.",
    nothing_flagged: "Kein Kontoauszug ist markiert.",
    likely_wrong_sign: "wahrscheinlich mit falschem Vorzeichen gelesen",
    likely_read_twice: "wahrscheinlich doppelt gelesen",
    likely_not_read: "wahrscheinlich eine Buchung nicht gelesen",
    likely_missing: "Kontoauszug fehlt",
    likely_overlap: "Zeiträume überschneiden sich",
    likely_in_kmymoney: "wahrscheinlich in KMyMoney",
    accepted: "Akzeptiert",
    accept: "Akzeptieren",
    accept_reason: "Grund",
    accept_example: "z. B. DNB hat für März keinen Kontoauszug ausgestellt",
    take_back: "Zurücknehmen",
    cannot_accept: "Lässt sich nicht akzeptieren: Der Kontoauszug wurde falsch gelesen. Die Markierung verschwindet, sobald er mit einem korrigierten Import erneut gelesen ist.",
    possibly_changing: "kann sich ändern",
    possibly_changing_explained: "Die Buchungen ihres Kontoauszugs ergeben nicht seinen Endsaldo; sie kann sich ändern, wenn er erneut gelesen wird.",
    flagged_on_account: "Markierte Kontoauszüge",
    depot_mismatches: |documents| match documents {
        1 => "1 Dokument eines Depots passt nicht zum Depot".to_string(),
        n => format!("{n} Dokumente eines Depots passen nicht zum Depot"),
    },
    depot_mismatches_title: "Dokumente eines Depots, die nicht passen",
    depot_mismatches_explained: "Diese Dokumente nennen einen Bestand oder ein Guthaben, das im Depot oder auf seinem Konto an dem Tag nicht so ist, oder einen Gewinn eines Verkaufs, der nicht dem nach dem Fifo-Verfahren berechneten entspricht. Der Eintrag verschwindet von selbst, sobald es passt.",
    by_document: "laut Dokument",
    in_depot: "im Depot",
    cash_by_document: "Guthaben laut Dokument",
    no_cash_account: "kein Konto",
    gain_by_document: "Gewinn laut Abrechnung",
    gain_computed: "berechnet",
    to_review: |transactions| match transactions {
        1 => "1 Buchung zu prüfen".to_string(),
        n => format!("{n} Buchungen zu prüfen"),
    },
    review_title: "Zu prüfen",
    review_explained: "Buchungen ab 2025 ohne Kategorie oder mit einer vorgeschlagenen, nach Empfänger, der mit den meisten zuerst. Ein Vorschlag lässt sich für alle Buchungen des Empfängers auf einmal bestätigen; eine Buchung öffnet sich in ihrem Konto. Automatische Kategorien sind nicht dabei; das Konto zeigt sie mit dem Filter „Nur automatische Kategorien“.",
    nothing_to_review: "Nichts zu prüfen.",
    confirm: |category, transactions| format!("{category} bestätigen ({transactions})"),
    no_exchange_rate: "Wechselkurse nicht abrufbar: Umbuchungen zwischen Währungen warten",
    no_prices: "Kurse nicht abrufbar",
    no_price_reason: |reason| match reason {
        NoPriceReason::NoIsin => "ohne ISIN",
        NoPriceReason::NotFound => "bei Yahoo Finance nicht gefunden",
        NoPriceReason::Failed => "Abruf fehlgeschlagen",
    },
    no_payee: "Ohne Empfänger",
    split_last_time: "letztes Mal aufgeteilt",
    only_automatic: "Nur automatische Kategorien",
    proposed_transfers: |transfers| match transfers {
        1 => "1 vorgeschlagene Umbuchung".to_string(),
        n => format!("{n} vorgeschlagene Umbuchungen"),
    },
    transfers_title: "Vorgeschlagene Umbuchungen",
    transfers_explained: "Zu diesen Buchungen passt mehr als eine Buchung auf einem anderen eigenen Konto, oder zwischen zwei Währungen nur ungefähr. Eine Gegenbuchung bestätigen, oder die Buchung als Einnahme oder Ausgabe zum Prüfen geben.",
    nothing_proposed: "Keine Umbuchung vorgeschlagen.",
    candidates: "Mögliche Gegenbuchungen",
    confirm_transfer: "Bestätigen",
    not_a_transfer: "Keine Umbuchung",
    transfer_to: "Umbuchung auf …",
    other_leg_missing: "Gegenbuchung fehlt",
    transfer: "Umbuchung",
    undo_transfer: "Umbuchung aufheben",
    join_transfer: "Mit einer Buchung zur Umbuchung verbinden",
    no_candidates: "Keine Buchung auf einem anderen Konto passt.",
    open_transfers: |transfers| match transfers {
        1 => "1 offene Umbuchung älter als zwei Wochen".to_string(),
        n => format!("{n} offene Umbuchungen älter als zwei Wochen"),
    },
    open_transfers_title: "Offene Umbuchungen",
    open_transfers_explained: "Diese Buchungen sind Umbuchungen auf ein anderes eigenes Konto, dessen Kontoauszug mit der Gegenbuchung noch nicht importiert ist. Sie zählen weder als Einnahme noch als Ausgabe; sobald der Kontoauszug importiert ist, wird die Gegenbuchung zugeordnet.",
    nothing_open: "Keine offene Umbuchung.",
    other_leg_on: "Gegenbuchung auf",
    older_than_two_weeks: "älter als zwei Wochen",
    securities: "Wertpapiere",
    security: "Wertpapier",
    units_held: "Stück",
    cost_basis: "Anschaffungskosten",
    price: "Kurs",
    value: "Wert",
    unrealized_gain: "Nicht realisierter Gewinn",
    realized_gain: "Realisierter Gewinn",
    distributions: "Ausschüttungen",
    total_gain: "Gewinn gesamt",
    show_sold: "Verkaufte Wertpapiere zeigen",
    hide_sold: "Verkaufte Wertpapiere ausblenden",
    sold: "verkauft",
    no_price: "kein Kurs",
    no_securities: "Keine Wertpapiere.",
    depot_total: "Summe",
    all_depots: "Alle Depots",
    price_from_history: "aus KMyMoney",
    price_from_document: "aus Dokument",
    price_fetched: "online abgerufen",
    price_entered: "von Hand eingegeben",
    open_security: "Wertpapier öffnen",
    latest_price: "Letzter Kurs",
    entered_prices: "Kurse von Hand",
    entered_prices_hint: "Ein Kurs von Hand zählt nur an einem Tag, für den weder ein Dokument noch KMyMoney noch die Online-Quelle einen Kurs hat.",
    day: "Tag",
    price_in: "Kurs in",
    enter_price: "Eintragen",
    counts: "zählt",
    does_not_count: "zählt nicht, der Tag hat einen anderen Kurs",
    remove: "Entfernen",
    no_entered_prices: "Keine Kurse von Hand.",
    kind_of_view: "Ansicht wählen",
    table_view: "Tabelle",
    graph_view: "Grafik",
    narrow_to: "Depot oder Wertpapier",
    graph_range: "Zeitraum wählen",
    one_year: "1 Jahr",
    five_years: "5 Jahre",
    all_years: "Alles",
    securities_chart: "Wert und Anschaffungskosten der Wertpapiere",
    price_invalid: "Kein gültiger Kurs.",
    day_invalid: "Kein Tag bis heute.",
};

const NORWEGIAN: Texts = Texts {
    overview: "Oversikt",
    settings: "Innstillinger",
    menu: "Meny",
    net_worth: "Formue",
    reporting_currency: "Valuta",
    total: "Totalt",
    without: "Uten",
    rate_missing: "ingen valutakurs fra Norges Bank",
    spending_report: "Inntekter og utgifter",
    income: "Inntekter",
    spending: "Utgifter",
    income_less_spending: "Differanse",
    without_category: "Uten kategori",
    of_it_proposed: "herav foreslått",
    directly: "direkte",
    transactions_of: |name| format!("Transaksjoner: {name}"),
    back_to_report: "Tilbake til rapporten",
    days: "Periode",
    kind_of_period: "Velg periode",
    previous: "Forrige",
    next: "Neste",
    from_day: "Fra",
    through_day: "Til",
    proposed_transfers_left_out: |legs| match legs {
        1 => "1 kontobevegelse er foreslått som overføring og ikke medregnet.".to_string(),
        n => format!("{n} kontobevegelser er foreslått som overføring og ikke medregnet."),
    },
    nothing_in_period: "Ingen inntekter eller utgifter i denne perioden.",
    spending_this_month: "Utgifter denne måneden",
    monthly_average: "Månedssnitt for de 12 månedene før",
    trends: "Utvikling i kategoriene",
    add_category: "Legg til kategori …",
    remove_named: |name| format!("Fjern {name}"),
    at_most_six: "Høyst seks kategorier: fjern en for å velge en annen.",
    choose_trend_categories: "Velg opptil seks kategorier for å se utviklingen deres.",
    trend_chart: "Utviklingen som diagram",
    per_month_line: "per måned",
    moving_average: "glidende gjennomsnitt over 12 måneder",
    not_complete: "ikke avsluttet ennå",
    no_bank: "Uten bank",
    show_closed: "Vis avsluttede kontoer",
    hide_closed: "Skjul avsluttede kontoer",
    closed: "avsluttet",
    loading: "Laster …",
    failed: "Kunne ikke lastes.",
    search: "Mottaker, transaksjonstekst eller beløp",
    search_label: "Søk",
    jump_to: "Gå til",
    year: "År",
    month: "Måned",
    newest: "Nyeste",
    whole_year: "hele året",
    months: [
        "januar",
        "februar",
        "mars",
        "april",
        "mai",
        "juni",
        "juli",
        "august",
        "september",
        "oktober",
        "november",
        "desember",
    ],
    no_transactions: "Ingen transaksjoner.",
    nothing_found: "Ingenting funnet.",
    load_more: "Last flere",
    parts: "deler",
    from_kmymoney: "fra KMyMoney",
    automatic: "automatisk",
    automatic_explained: "Mottakeren har hittil alltid hatt denne kategorien.",
    automatic_transfer_explained: "Begge sider koblet fra kontoutskriftene: ingenting annet passet.",
    proposed: "foreslått",
    proposed_explained: "Mottakeren har hittil oftest hatt denne kategorien; ikke bekreftet ennå.",
    category: "Kategori",
    statement_text: "Transaksjonstekst",
    payee: "Mottaker",
    change_payee: "Endre mottaker",
    choose_category: "Velg kategori",
    change_category: "Endre kategori",
    for_this_payee: "For denne mottakeren",
    most_used: "Mest brukt",
    all_categories: "Alle kategorier",
    search_category: "Søk etter kategori",
    no_category_found: "Ingen kategori funnet.",
    split: "Del opp",
    change_split: "Endre fordelingen",
    undo_split: "Opphev fordelingen",
    add_part: "Legg til del",
    remove_part: "Fjern del",
    part_amount: "Beløp",
    part_note: "Notat",
    left_for_last: "Rest",
    split_explained: "Et beløp uten fortegn går i transaksjonens retning. Den siste delen får det som er igjen.",
    payees: "Mottakere",
    payees_explained: "Å gi nytt navn endrer navnet på alle mottakerens transaksjoner, også dem fra KMyMoney. Å slå sammen legger en mottaker inn i en annen: transaksjonene og transaksjonstekstene som førte til den, hører da til den som blir igjen, også for transaksjoner importert senere.",
    no_payees: "Ingen mottakere.",
    filter_payees: "Søk etter mottaker",
    payee_transactions: |transactions| match transactions {
        1 => "1 transaksjon".to_string(),
        n => format!("{n} transaksjoner"),
    },
    rename: "Gi nytt navn",
    merge: "Slå sammen",
    merge_into: "Slå sammen med",
    payee_name_taken: "Det finnes allerede en mottaker med dette navnet; slå dem sammen.",
    no_such_payee: "Det finnes ingen mottaker med dette navnet.",
    generic: "samlemottaker",
    generic_explained: "En samlemottaker som «Supermarked» samler mange butikker: det KMyMoney lærte for den, gjelder ikke, og importerte transaksjoner får mottakeren fra transaksjonsteksten sin. Transaksjonene fra KMyMoney beholder den. En samlemottaker slås ikke sammen.",
    mark_generic: "Merk som samlemottaker",
    unmark_generic: "Ikke samlemottaker",
    categories: "Kategorier",
    categories_explained: "Hver kategori har et tysk og et norsk navn og står øverst eller under en annen, så dypt som ønsket. En kategori som flyttes, tar med seg underkategoriene sine. Å slå sammen legger en kategori inn i en annen: transaksjonene, også dem fra KMyMoney, og det som er lært av dem for mottakerne, hører da til den som blir igjen.",
    no_categories: "Ingen kategorier.",
    new_category: "Ny kategori",
    add_subcategory: "Underkategori",
    change: "Endre",
    name_de: "Tysk navn",
    name_no: "Norsk navn",
    under: "Under",
    at_the_top: "Øverst",
    category_name_taken: "Det finnes allerede en kategori med dette navnet der.",
    category_under_itself: "En kategori kan ikke stå under seg selv eller en av sine underkategorier.",
    both_names: "En kategori trenger et tysk og et norsk navn.",
    confirm_delete_category: "Slette denne kategorien?",
    left_without_category: |transactions| match transactions {
        0 => "Ingen transaksjon har denne kategorien.".to_string(),
        1 => "1 transaksjon blir uten kategori; fra 2025 kommer den på listen til gjennomgang."
            .to_string(),
        n => format!(
            "{n} transaksjoner blir uten kategori; de fra 2025 kommer på listen til gjennomgang."
        ),
    },
    intermediary: "mellomledd",
    intermediary_explained: "Transaksjonsteksten sier ikke hvem som står bak.",
    splits: "Fordeling",
    transfer_with: "Overføring med",
    other_side: "Motpost",
    balance: "Saldo",
    things_to_do: "Å gjøre",
    nothing_to_do: "Ingenting å gjøre.",
    dismiss: "Skjul",
    no_backup_yet: "Ingen sikkerhetskopi bekreftet ennå",
    backup_days_ago: |days| format!("Siste sikkerhetskopi for {days} dager siden"),
    api_key: "API-nøkkel",
    api_key_explained: "Med API-nøkkelen henter sikkerhetskopiprogrammet på den bærbare datamaskinen sikkerhetskopien, uten innlogging. Den åpner ingenting annet. En ny API-nøkkel avslutter den gamle.",
    no_api_key: "Ingen API-nøkkel ennå.",
    api_key_made: "API-nøkkel opprettet",
    make_api_key: "Lag ny API-nøkkel",
    backup_confirmed: "Siste sikkerhetskopi bekreftet",
    log_out_everywhere: "Logg ut på alle enheter",
    new_version: "Ny versjon tilgjengelig: last inn på nytt",
    not_deployed: |commits| match commits {
        1 => "1 commit ikke deployet".to_string(),
        n => format!("{n} commits ikke deployet"),
    },
    version: "Versjon",
    app_version: "Denne appen:",
    deployed_version: "På serveren:",
    of: "fra",
    unknown_version: "ukjent",
    upstream_same: "Samme som standardgrenen på GitHub.",
    upstream_newer: "Nyere enn standardgrenen på GitHub.",
    upstream_behind: |commits| match commits {
        1 => "1 commit bak standardgrenen på GitHub.".to_string(),
        n => format!("{n} commits bak standardgrenen på GitHub."),
    },
    upstream_not_on_github: "Commiten er ikke på GitHub.",
    upstream_unknown: "Kunne ikke spørre GitHub.",
    account_number: "Kontonummer",
    no_account_number: "Ingen kontonummer",
    upload: "Last opp dokumenter",
    upload_explained: "Velg flere PDF-er eller zip-filer på en gang: hver kontoutskrift blir gjenkjent og arkivert under sin konto, hver PDF i en zip-fil som om den var lastet opp alene.",
    choose_files: "Velg PDF-er eller zip-filer",
    sending: |files| format!("Laster opp {} …", files_no(files)),
    sent_of: |sent, total| format!("{sent} av {total} MB"),
    filing: |files| format!("Gjenkjenner og arkiverer {} …", files_no(files)),
    upload_failed: "Opplastingen mislyktes.",
    filed: "Arkivert",
    already_there_as: "Finnes allerede som",
    refused: "Avvist",
    not_pdf: "ikke en PDF",
    not_pdf_in_zip: "ikke en PDF, ikke lest",
    zip_in_zip: "en zip i zip-filen, ikke lest",
    broken_zip: "kan ikke leses, ikke lest",
    not_recognized: "ikke gjenkjent",
    not_stored: "ikke lagret, last opp på nytt",
    to_file: "Til arkivering",
    to_file_after: "til arkivering",
    no_account_with_number: "ingen konto med dette nummeret",
    documents_to_file: |documents| match documents {
        1 => "1 dokument å arkivere".to_string(),
        n => format!("{n} dokumenter å arkivere"),
    },
    to_file_title: "Dokumenter til arkivering",
    to_file_explained: "Disse dokumentene kunne ikke appen arkivere selv. Når de er arkivert, ligger de i arkivet; kontoutskrifter arkivert for hånd blir ikke importert.",
    go_to_file: "Til dokumentene som skal arkiveres",
    nothing_to_file: "Ingenting å arkivere.",
    uploaded: "Lastet opp",
    open_pdf: "Åpne PDF",
    was_filed: "Det var arkivert under",
    bank: "Bank",
    new_bank: "Ny bank …",
    new_bank_name: "Navn på den nye banken",
    account: "Konto",
    no_account_choice: "Ingen konto",
    kind: "Type",
    statement: "Kontoutskrift",
    bank_document: "Bankdokument",
    document_type: "Dokumenttype",
    document_types: [
        "Årsoppgave",
        "Gebyroppgave",
        "Beholdningsoversikt",
        "Transaksjonsmelding",
        "Renteendring",
        "Vilkårsendring",
        "Vilkår",
        "Brev",
    ],
    date: "Dato",
    period_from: "Fra (tom for den første kontoutskriften)",
    period_to: "Til",
    file_it: "Arkiver",
    tick: "Velg",
    tick_all: "Velg alle",
    file_ticked: |n| match n {
        1 => "Arkiver 1 valgt dokument".to_string(),
        n => format!("Arkiver {n} valgte dokumenter"),
    },
    dated_by_name: "Hvert dokument dateres etter datoen i filnavnet; en kontoutskrift slutter den dagen.",
    not_dated: |files| {
        format!(
            "Ikke arkivert, filnavnet har ingen dato: {}",
            files.join(", ")
        )
    },
    delete: "Slett",
    confirm_delete: "Slette dette dokumentet?",
    existing_account: "Under en eksisterende konto, som får dette nummeret",
    new_account: "Under en ny konto",
    new_account_name: "Navn på den nye kontoen",
    name_taken: "Det finnes allerede en konto med dette navnet.",
    no_opening_balance: "Inngående saldo på kontoutskriften kunne ikke leses.",
    filing_failed: "Kunne ikke arkiveres.",
    proposed_account: "Ny konto",
    proposed_depot: "Nytt depot",
    existing_taken: |name| format!("Finnes: {name}"),
    currency: "Valuta",
    new_depot_name: "Navn på det nye depotet",
    depot_number: "Depotnummer",
    not_an_amount: "Inngående saldo er ikke et beløp.",
    not_its_number: "Med dette nummeret ville kontoutskriften ikke bli arkivert under kontoen.",
    until: "til",
    archive: "Arkiv",
    archive_empty: "Arkivet er tomt.",
    documents: |documents| match documents {
        1 => "1 dokument".to_string(),
        n => format!("{n} dokumenter"),
    },
    general_documents: "Generelle dokumenter",
    no_documents_for_account: "Denne kontoen har ingen dokumenter i arkivet.",
    documents_in_archive: "Dokumenter i arkivet",
    filed_under: "Arkivert under",
    recognized_by_app: "Gjenkjent og arkivert av appen.",
    filed_by_hand: "Arkivert for hånd.",
    uploaded_as: "Lastet opp som",
    back_to_archive: "Til arkivet",
    refile: "Arkiver på nytt",
    back_to_list: "Tilbake til dokumentene til arkivering",
    refiled: "Arkivert på nytt.",
    read_from_document: "Appen leste arkiveringen fra kontoutskriften; den endres ikke for hånd.",
    change_number: "Endre nummer",
    account_name: "Navn",
    name_empty: "En konto trenger et navn.",
    depot_of_account: "Oppgjørskonto for depotet",
    no_depot: "Ingen",
    number_explained: "Kontoutskrifter appen gjenkjenner, arkiveres under kontoen med nummeret deres.",
    without_statements: "Kontoutskrifter importeres ikke",
    without_statements_explained: "Overføringer til og fra denne kontoen føres også her, ut fra den andre kontoens kontoutskrift.",
    closing_date: "Avsluttet",
    closing_date_explained: "Tomt: dagen for siste overføring fra kontoen.",
    result: "Resultat ved avslutning",
    result_category: "Kategori for alle resultater",
    choose_result_category: "Velg kategori",
    derived: "avledet",
    derived_explained: "Avledet fra den andre kontoens kontoutskrift, ikke importert.",
    save: "Lagre",
    cancel: "Avbryt",
    number_taken: |account| format!("Kontoen {account} har dette nummeret allerede."),
    not_saved: "Kunne ikke lagres.",
    imported: |transactions| match transactions {
        1 => "1 transaksjon importert".to_string(),
        n => format!("{n} transaksjoner importert"),
    },
    not_imported: "Arkivert, ikke importert",
    import_layout: "ukjent oppsett av kontoutskriften",
    import_line: "linje ikke forstått:",
    replaced_by: "erstattet av kontoutskriften",
    overlaps: "overlapper med kontoutskriften",
    statements_not_imported: |statements| match statements {
        1 => "1 kontoutskrift ikke importert".to_string(),
        n => format!("{n} kontoutskrifter ikke importert"),
    },
    not_imported_title: "Kontoutskrifter som ikke er importert",
    not_imported_explained: "Disse kontoutskriftene er arkivert, men appen kunne ikke lese alle transaksjonene deres, eller perioden deres overlapper delvis med perioden til en importert kontoutskrift; derfor er ingen av dem importert. De leses igjen så snart appen kan lese dem.",
    nothing_not_imported: "Alle kontoutskrifter er importert.",
    go_to_not_imported: "Til kontoutskriftene som ikke er importert",
    statements_missing: |statements| match statements {
        1 => "1 kontoutskrift mangler trolig".to_string(),
        n => format!("{n} kontoutskrifter mangler trolig"),
    },
    missing_title: "Manglende kontoutskrifter",
    missing_explained: "Disse kontoutskriftene er trolig ikke lastet opp ennå: mellom to kontoutskrifter for en konto mangler dager eller numre, eller den siste sluttet lenger siden enn det som er vanlig for kontoen, pluss to uker. Tiden fra 1.1.2025 teller.",
    nothing_missing: "Ingen kontoutskrift mangler.",
    number_short: "nr.",
    none_since: "ingen siden",
    statements: |statements| match statements {
        1 => "1 kontoutskrift".to_string(),
        n => format!("{n} kontoutskrifter"),
    },
    statements_to_read_again: |banks, statements| match statements {
        1 => format!("{banks} leses bedre: 1 kontoutskrift å lese på nytt"),
        n => format!("{banks} leses bedre: {n} kontoutskrifter å lese på nytt"),
    },
    read_again_title: "Les kontoutskrifter på nytt",
    read_again_explained: "Appen leser nå kontoutskrifter fra disse bankene bedre. Når de leses på nytt, blir datoer, beløp og tekster det kontoutskriften sier; kategori og mottaker blir værende på hver transaksjon som fortsatt finnes.",
    read_again_button: "Les alle på nytt",
    reading_again: "Leser på nytt …",
    read_again_failed: "Lesingen på nytt mislyktes.",
    nothing_to_read_again: "Ingen kontoutskrifter å lese på nytt.",
    nothing_changed: "Alle lest på nytt; ingen er endret.",
    all_read_again: "Alle lest på nytt. Disse er endret:",
    no_longer_recognized: "Ikke lenger gjenkjent, venter i listen over dokumenter å arkivere",
    filed_before: "Før arkivert som",
    waited_to_file: "Ventet før i listen over dokumenter å arkivere",
    now_imported: "Nå importert",
    no_longer_imported: "Ikke lenger importert",
    transaction_added: "Ny",
    transaction_gone: "Borte",
    transaction_corrected: "Korrigert",
    had: "hadde",
    field_date: "dato",
    field_amount: "beløp",
    field_text: "tekst",
    field_details: "detaljer",
    date_of_use: "Brukt",
    value_date: "Rentedato",
    other_party: "Motpart",
    transaction_kind: "Transaksjonstype",
    bank_category: "Bankens kategori",
    reference: "Referanse",
    original_amount: "Opprinnelig beløp",
    exchange_rate: "Valutakurs",
    card_fee: "Kortgebyr",
    archive_reference: "Bankens arkivreferanse",
    statement_number: "Utskriftsnummer",
    opening_balance: "Inngående saldo",
    closing_balance: "Utgående saldo",
    imported_transactions: "Importerte transaksjoner",
    read_by: "Lest av",
    does_not_add_up: "Inngående saldo og transaksjonene gir ikke utgående saldo, differanse",
    not_closing_balance_of: "Inngående saldo er ikke utgående saldo på kontoutskriften",
    difference: "differanse",
    not_kmymoneys_balance: "Stemmer ikke med saldoen fra KMyMoney per 31.12.2024, differanse",
    unreconciled: "Månedens kjøp og salg gir ikke beholdningen i depotet, differanse",
    units: "andeler",
    worked_out: "beregnet",
    without_units: |trades| match trades {
        1 => "1 handel uten antall".to_string(),
        n => format!("{n} handler uten antall"),
    },
    statements_flagged: |statements| match statements {
        1 => "1 kontoutskrift flagget".to_string(),
        n => format!("{n} kontoutskrifter flagget"),
    },
    flagged_title: "Flaggede kontoutskrifter",
    flagged_explained: "Disse kontoutskriftene er importert, men består ikke en kontroll: transaksjonene gir ikke utgående saldo, inngående saldo er ikke utgående saldo på den forrige, eller den første stemmer ikke med saldoen fra KMyMoney. Flagget forsvinner av seg selv så snart kontrollen består. Det ingenting kan rette, kan aksepteres med en begrunnelse ved kontoutskriften.",
    nothing_flagged: "Ingen kontoutskrift er flagget.",
    likely_wrong_sign: "trolig lest med feil fortegn",
    likely_read_twice: "trolig lest to ganger",
    likely_not_read: "trolig en transaksjon som ikke er lest",
    likely_missing: "kontoutskrift mangler",
    likely_overlap: "periodene overlapper",
    likely_in_kmymoney: "trolig i KMyMoney",
    accepted: "Akseptert",
    accept: "Aksepter",
    accept_reason: "Begrunnelse",
    accept_example: "f.eks. DNB utstedte ingen kontoutskrift for mars",
    take_back: "Ta tilbake",
    cannot_accept: "Kan ikke aksepteres: kontoutskriften er lest feil. Flagget forsvinner så snart den er lest på nytt med en rettet import.",
    possibly_changing: "kan endres",
    possibly_changing_explained: "Transaksjonene i kontoutskriften gir ikke utgående saldo; den kan endres når kontoutskriften leses på nytt.",
    flagged_on_account: "Flaggede kontoutskrifter",
    depot_mismatches: |documents| match documents {
        1 => "1 dokument for et depot stemmer ikke med depotet".to_string(),
        n => format!("{n} dokumenter for et depot stemmer ikke med depotet"),
    },
    depot_mismatches_title: "Dokumenter for et depot som ikke stemmer",
    depot_mismatches_explained: "Disse dokumentene oppgir en beholdning eller en saldo som depotet eller kontoen ikke har den dagen, eller en gevinst ved et salg som ikke er den som er beregnet etter først inn, først ut. Linjen forsvinner av seg selv så snart det stemmer.",
    by_document: "ifølge dokumentet",
    in_depot: "i depotet",
    cash_by_document: "kontantbeholdning ifølge dokumentet",
    no_cash_account: "ingen konto",
    gain_by_document: "gevinst ifølge sluttseddelen",
    gain_computed: "beregnet",
    to_review: |transactions| match transactions {
        1 => "1 transaksjon å gå gjennom".to_string(),
        n => format!("{n} transaksjoner å gå gjennom"),
    },
    review_title: "Til gjennomgang",
    review_explained: "Transaksjoner fra 2025 uten kategori eller med en foreslått, etter mottaker, den med flest først. Et forslag kan bekreftes for alle mottakerens transaksjoner på én gang; en transaksjon åpnes på kontoen sin. Automatiske kategorier er ikke med; kontoen viser dem med filteret «Bare automatiske kategorier».",
    nothing_to_review: "Ingenting å gå gjennom.",
    confirm: |category, transactions| format!("Bekreft {category} ({transactions})"),
    no_exchange_rate: "Valutakurser kunne ikke hentes: overføringer mellom valutaer venter",
    no_prices: "Kurser kunne ikke hentes",
    no_price_reason: |reason| match reason {
        NoPriceReason::NoIsin => "uten ISIN",
        NoPriceReason::NotFound => "ikke funnet hos Yahoo Finance",
        NoPriceReason::Failed => "henting feilet",
    },
    no_payee: "Uten mottaker",
    split_last_time: "delt opp sist",
    only_automatic: "Bare automatiske kategorier",
    proposed_transfers: |transfers| match transfers {
        1 => "1 foreslått overføring".to_string(),
        n => format!("{n} foreslåtte overføringer"),
    },
    transfers_title: "Foreslåtte overføringer",
    transfers_explained: "Til disse transaksjonene passer mer enn én transaksjon på en annen egen konto, eller mellom to valutaer bare omtrent. Bekreft en motpost, eller send transaksjonen til gjennomgang som inntekt eller utgift.",
    nothing_proposed: "Ingen overføring foreslått.",
    candidates: "Mulige motposter",
    confirm_transfer: "Bekreft",
    not_a_transfer: "Ikke en overføring",
    transfer_to: "Overføring til …",
    other_leg_missing: "motpost mangler",
    transfer: "Overføring",
    undo_transfer: "Opphev overføringen",
    join_transfer: "Koble med en transaksjon til en overføring",
    no_candidates: "Ingen transaksjon på en annen konto passer.",
    open_transfers: |transfers| match transfers {
        1 => "1 åpen overføring eldre enn to uker".to_string(),
        n => format!("{n} åpne overføringer eldre enn to uker"),
    },
    open_transfers_title: "Åpne overføringer",
    open_transfers_explained: "Disse transaksjonene er overføringer til en annen egen konto der kontoutskriften med motposten ikke er importert ennå. De teller verken som inntekt eller utgift; når kontoutskriften er importert, kobles motposten til.",
    nothing_open: "Ingen åpen overføring.",
    other_leg_on: "Motpost på",
    older_than_two_weeks: "eldre enn to uker",
    securities: "Verdipapirer",
    security: "Verdipapir",
    units_held: "Antall",
    cost_basis: "Inngangsverdi",
    price: "Kurs",
    value: "Verdi",
    unrealized_gain: "Urealisert gevinst",
    realized_gain: "Realisert gevinst",
    distributions: "Utbytte",
    total_gain: "Samlet gevinst",
    show_sold: "Vis solgte verdipapirer",
    hide_sold: "Skjul solgte verdipapirer",
    sold: "solgt",
    no_price: "ingen kurs",
    no_securities: "Ingen verdipapirer.",
    depot_total: "Sum",
    all_depots: "Alle depoter",
    price_from_history: "fra KMyMoney",
    price_from_document: "fra dokument",
    price_fetched: "hentet på nett",
    price_entered: "lagt inn manuelt",
    open_security: "Åpne verdipapir",
    latest_price: "Siste kurs",
    entered_prices: "Manuelle kurser",
    entered_prices_hint: "En manuell kurs teller bare på en dag som verken et dokument, KMyMoney eller nettkilden har en kurs for.",
    day: "Dag",
    price_in: "Kurs i",
    enter_price: "Legg inn",
    counts: "teller",
    does_not_count: "teller ikke, dagen har en annen kurs",
    remove: "Fjern",
    no_entered_prices: "Ingen manuelle kurser.",
    kind_of_view: "Velg visning",
    table_view: "Tabell",
    graph_view: "Graf",
    narrow_to: "Depot eller verdipapir",
    graph_range: "Velg periode",
    one_year: "1 år",
    five_years: "5 år",
    all_years: "Alt",
    securities_chart: "Verdi og anskaffelseskost for verdipapirene",
    price_invalid: "Ingen gyldig kurs.",
    day_invalid: "Ingen dag til og med i dag.",
};

fn files_de(files: u32) -> String {
    match files {
        1 => "1 Datei".into(),
        n => format!("{n} Dateien"),
    }
}

fn files_no(files: u32) -> String {
    match files {
        1 => "1 fil".into(),
        n => format!("{n} filer"),
    }
}

pub fn texts(language: Language) -> &'static Texts {
    match language {
        Language::German => &GERMAN,
        Language::Norwegian => &NORWEGIAN,
    }
}

impl Texts {
    /// That a total leaves out the currencies `missing`, as their rate is
    /// missing (US-53); none for a total that is complete.
    pub fn rates_missing(&self, missing: &[String]) -> Option<String> {
        (!missing.is_empty()).then(|| {
            format!(
                "{} {}: {}.",
                self.without,
                missing.join(", "),
                self.rate_missing
            )
        })
    }

    /// What a line of the things to do says.
    pub fn thing_to_do(&self, line: &ThingToDo) -> String {
        match line {
            ThingToDo::Backup { days_ago: None } => self.no_backup_yet.to_string(),
            ThingToDo::Backup {
                days_ago: Some(days),
            } => (self.backup_days_ago)(*days),
            ThingToDo::Reload => self.new_version.to_string(),
            ThingToDo::ToFile { documents } => (self.documents_to_file)(*documents),
            ThingToDo::NotImported { statements } => (self.statements_not_imported)(*statements),
            ThingToDo::ReadAgain(pending) => {
                (self.statements_to_read_again)(&pending.banks.join(", "), pending.statements)
            }
            ThingToDo::Missing { statements } => (self.statements_missing)(*statements),
            ThingToDo::Flagged { statements } => (self.statements_flagged)(*statements),
            ThingToDo::DepotMismatches { documents } => (self.depot_mismatches)(*documents),
            ThingToDo::ProposedTransfers { transfers } => (self.proposed_transfers)(*transfers),
            ThingToDo::OpenTransfers { transfers } => (self.open_transfers)(*transfers),
            ThingToDo::ToReview { transactions } => (self.to_review)(*transactions),
            ThingToDo::NoExchangeRate => self.no_exchange_rate.to_string(),
            ThingToDo::NoPrices { securities } => {
                let securities: Vec<String> = securities
                    .iter()
                    .map(|NoPrice { security, reason }| {
                        format!("{security} ({})", (self.no_price_reason)(*reason))
                    })
                    .collect();
                format!("{}: {}", self.no_prices, securities.join(", "))
            }
            ThingToDo::Deploy { commits } => (self.not_deployed)(*commits),
        }
    }

    /// What of an account's statements is missing, and how many statements
    /// it most likely is (US-30): "01.02.2025–31.03.2025 · Nr. 2–3 · 2
    /// Kontoauszüge", or "keiner seit 01.11.2025 · 1 Kontoauszug".
    pub fn missing(&self, language: Language, missing: &Missing, statements: u64) -> String {
        let mut parts = Vec::new();
        match missing {
            Missing::Gap { days, numbers } => {
                if let Some(days) = days {
                    parts.push(self.period(language, days));
                }
                if let Some(Numbers { first, last }) = numbers {
                    parts.push(match first == last {
                        true => format!("{} {first}", self.number_short),
                        false => format!("{} {first}–{last}", self.number_short),
                    });
                }
            }
            Missing::Overdue { since } => parts.push(format!(
                "{} {}",
                self.none_since,
                language.format_date(since)
            )),
        }
        parts.push((self.statements)(statements));
        parts.join(" · ")
    }

    /// A version as the settings show it, in `language`: "0123abc vom
    /// 19.12.2026 um 17:19 UTC", or that it is not known.
    pub fn version_of(&self, language: Language, version: Option<&Version>) -> String {
        match version {
            Some(version) => format!(
                "{} {} {}",
                version.short(),
                self.of,
                language.format_moment(&version.date)
            ),
            None => self.unknown_version.to_string(),
        }
    }

    /// What became of an uploaded file (US-17): "Abgelegt: DNB · DNB
    /// brukskonto · 01.01.2025–31.01.2025", that it waits to be filed
    /// (US-19), or why it was refused.
    pub fn outcome(&self, language: Language, outcome: &Outcome) -> String {
        match outcome {
            Outcome::Filed(filing) => format!("{}: {}", self.filed, self.filing(language, filing)),
            Outcome::Imported {
                filing,
                transactions,
            } => format!(
                "{}: {} · {}",
                self.filed,
                self.filing(language, filing),
                (self.imported)(*transactions)
            ),
            Outcome::NotImported { filing, problem } => format!(
                "{}: {} · {}",
                self.not_imported,
                self.filing(language, filing),
                self.import_problem(language, problem)
            ),
            Outcome::Replaced { filing, by } => format!(
                "{}: {} · {}",
                self.filed,
                self.filing(language, filing),
                self.replaced_by_statement(language, by)
            ),
            Outcome::ToFile(read) => format!("{}: {}", self.to_file, self.read(language, read)),
            Outcome::AlreadyThere { place, file } => {
                let place = match place {
                    Place::Filed(filing) => self.filing(language, filing),
                    Place::ToFile(_) => self.to_file_after.to_string(),
                };
                format!("{} {file}: {place}", self.already_there_as)
            }
            Outcome::Refused(refusal) => {
                let reason = match refusal {
                    Refusal::NotPdf => self.not_pdf,
                    Refusal::NotPdfInZip => self.not_pdf_in_zip,
                    Refusal::ZipInZip => self.zip_in_zip,
                    Refusal::BrokenZip => self.broken_zip,
                    Refusal::NotStored => self.not_stored,
                };
                format!("{}: {reason}", self.refused)
            }
        }
    }

    /// How a statement read again is filed now (US-28): as filed, or that
    /// it is not recognized any more.
    pub fn filed_now(&self, language: Language, filing: Option<&Filing>) -> String {
        match filing {
            Some(filing) => self.filing(language, filing),
            None => self.no_longer_recognized.to_string(),
        }
    }

    /// One change to a statement read again (US-28): "Korrigiert (Betrag):
    /// 03.01.2025 −4,30 Visa → 03.01.2025 −43,00 Visa".
    pub fn statement_change(&self, language: Language, change: &StatementChange) -> String {
        match change {
            StatementChange::Refiled { was: Some(was) } => {
                format!("{}: {}", self.filed_before, self.filing(language, was))
            }
            StatementChange::Refiled { was: None } => self.waited_to_file.to_string(),
            StatementChange::NowImported => self.now_imported.to_string(),
            StatementChange::NoLongerImported => self.no_longer_imported.to_string(),
            StatementChange::Added { transaction } => format!(
                "{}: {}",
                self.transaction_added,
                self.read_transaction(language, transaction)
            ),
            StatementChange::Gone {
                transaction,
                interpretation,
            } => {
                let gone = format!(
                    "{}: {}",
                    self.transaction_gone,
                    self.read_transaction(language, transaction)
                );
                match interpretation {
                    Some(interpretation) => {
                        let set: Vec<&str> = interpretation
                            .payee
                            .iter()
                            .chain(&interpretation.categories)
                            .map(String::as_str)
                            .collect();
                        format!("{gone} · {} {}", self.had, set.join(", "))
                    }
                    None => gone,
                }
            }
            StatementChange::Changed { was, now } => {
                let fields: Vec<&str> = [
                    (was.date != now.date, self.field_date),
                    (was.amount != now.amount, self.field_amount),
                    (was.statement_text != now.statement_text, self.field_text),
                    (was.facts != now.facts, self.field_details),
                ]
                .into_iter()
                .filter_map(|(changed, field)| changed.then_some(field))
                .collect();
                format!(
                    "{} ({}): {} → {}",
                    self.transaction_corrected,
                    fields.join(", "),
                    self.read_transaction(language, was),
                    self.read_transaction(language, now)
                )
            }
        }
    }

    /// A transaction as read from a statement: its date, amount and the
    /// first line of its text.
    fn read_transaction(&self, language: Language, transaction: &ReadTransaction) -> String {
        let text = transaction
            .statement_text
            .as_deref()
            .and_then(|text| text.lines().next())
            .unwrap_or_default();
        format!(
            "{} {} {text}",
            language.format_date(&transaction.date),
            language.format_money(transaction.amount, &transaction.currency)
        )
        .trim_end()
        .to_string()
    }

    /// Why a statement was not imported (US-23).
    pub fn import_problem(&self, language: Language, problem: &ImportProblem) -> String {
        match problem {
            ImportProblem::Layout => self.import_layout.to_string(),
            ImportProblem::Line(line) => format!("{} {line}", self.import_line),
            ImportProblem::Overlaps(other) => self.overlaps_statement(language, other),
        }
    }

    /// The statement another overlaps in part (US-27): "überschneidet sich
    /// mit dem Kontoauszug 01.01.2025–31.01.2025".
    pub fn overlaps_statement(&self, language: Language, other: &OtherStatement) -> String {
        format!("{} {}", self.overlaps, self.period(language, &other.period))
    }

    /// The statement before one that does not continue it (US-32):
    /// "Anfangssaldo ist nicht der Endsaldo des Kontoauszugs
    /// 01.01.2025–31.01.2025".
    pub fn does_not_continue(&self, language: Language, previous: &OtherStatement) -> String {
        format!(
            "{} {}",
            self.not_closing_balance_of,
            self.period(language, &previous.period)
        )
    }

    /// Why a statement most likely does not add up (US-34): "wahrscheinlich
    /// doppelt gelesen: 13.01.2025 · Overføring Ola Hansen · −50,00 NOK".
    pub fn misread(&self, language: Language, misread: &Misread) -> String {
        match misread {
            Misread::WrongSign(suspect) => {
                format!(
                    "{}: {}",
                    self.likely_wrong_sign,
                    suspected(language, suspect)
                )
            }
            Misread::ReadTwice(suspect) => {
                format!(
                    "{}: {}",
                    self.likely_read_twice,
                    suspected(language, suspect)
                )
            }
            Misread::NotRead => self.likely_not_read.to_string(),
        }
    }

    /// The trade a transaction on a depot's cash account is (US-82): its
    /// security, and the units, negative for those sold, where known.
    pub fn trade(&self, language: Language, trade: &TradeLine) -> String {
        match trade.units {
            Some(units) if trade.worked_out => format!(
                "{}, {} {} ({})",
                trade.security,
                units_text(language, units),
                self.units,
                self.worked_out
            ),
            Some(units) => format!(
                "{}, {} {}",
                trade.security,
                units_text(language, units),
                self.units
            ),
            None => trade.security.clone(),
        }
    }

    /// A security a month of a depot does not add up for (US-82): its
    /// name and ISIN, the units unexplained, and how many of its trades
    /// have none.
    pub fn unreconciled(&self, language: Language, unreconciled: &Unreconciled) -> String {
        let units = units_text(language, unreconciled.difference);
        let mut text = format!(
            "{} ({}): {} {units} {}",
            unreconciled.security, unreconciled.isin, self.unreconciled, self.units
        );
        if unreconciled.unknown > 0 {
            text.push_str(&format!("; {}", (self.without_units)(unreconciled.unknown)));
        }
        text
    }

    /// What a document of a depot says that the ledger does not hold
    /// (US-94): "30.06.2025 · DNB Teknologi A im DNB ASK: laut Dokument 15,2468
    /// Stück, im Depot 14,3017 Stück", or "31.12.2025 · Guthaben laut
    /// Dokument 514,50 NOK, DNB Aksjesparekonto 0,00 NOK", or a sale's gain
    /// (US-57): "21.05.2025 · Beispiel Fonds, DiBa Depot: Gewinn laut
    /// Abrechnung −60,00 EUR, berechnet −45,00 EUR, Differenz 15,00 EUR".
    pub fn depot_mismatch(&self, language: Language, mismatch: &DepotMismatch) -> String {
        let day = language.format_date(&mismatch.day);
        match &mismatch.what {
            Mismatched::Units {
                depot,
                security,
                printed,
                held,
            } => format!(
                "{day} · {security}, {depot}: {} {} {}, {} {} {}",
                self.by_document,
                units_text(language, *printed),
                self.units,
                self.in_depot,
                units_text(language, *held),
                self.units
            ),
            Mismatched::Cash {
                account,
                printed,
                booked,
            } => format!(
                "{day} · {} {}, {}: {}",
                self.cash_by_document,
                language.format_money(printed.amount, &printed.currency),
                if account.is_empty() {
                    self.no_cash_account
                } else {
                    account
                },
                language.format_money(booked.amount, &booked.currency)
            ),
            Mismatched::Gain {
                depot,
                security,
                printed,
                computed,
            } => {
                let mut line = format!(
                    "{day} · {security}, {depot}: {} {}, {} {}",
                    self.gain_by_document,
                    language.format_money(printed.amount, &printed.currency),
                    self.gain_computed,
                    language.format_money(computed.amount, &computed.currency)
                );
                if printed.currency == computed.currency {
                    line += &format!(
                        ", {} {}",
                        self.difference,
                        language.format_money(computed.amount - printed.amount, &computed.currency)
                    );
                }
                line
            }
        }
    }

    /// Why a statement most likely does not continue the one before
    /// (US-34): "Kontoauszug fehlt: 01.02.2025–28.02.2025 · Nr. 2", or
    /// that the periods overlap.
    pub fn gap(&self, language: Language, gap: &Gap) -> String {
        match gap {
            Gap::Missing { days, numbers } => {
                let mut parts = Vec::new();
                if let Some(days) = days {
                    parts.push(self.period(language, days));
                }
                if let Some(Numbers { first, last }) = numbers {
                    parts.push(match first == last {
                        true => format!("{} {first}", self.number_short),
                        false => format!("{} {first}–{last}", self.number_short),
                    });
                }
                format!("{}: {}", self.likely_missing, parts.join(" · "))
            }
            Gap::Overlap => self.likely_overlap.to_string(),
        }
    }

    /// The transaction in KMyMoney that most likely makes the difference
    /// (US-34): "wahrscheinlich in KMyMoney: 30.12.2024 · Billett · −43,00
    /// NOK".
    pub fn in_kmymoney(&self, language: Language, suspect: &Suspect) -> String {
        format!(
            "{}: {}",
            self.likely_in_kmymoney,
            suspected(language, suspect)
        )
    }

    /// The statement replacing another (US-27): "ersetzt durch den
    /// Kontoauszug 01.12.2024–31.01.2025".
    pub fn replaced_by_statement(&self, language: Language, by: &OtherStatement) -> String {
        format!("{} {}", self.replaced_by, self.period(language, &by.period))
    }

    /// What the app read of a document to file: a statement's bank, number
    /// and period, or a bank document's bank, number, type and date, which
    /// no account has; or that it was not recognized.
    pub fn read(&self, language: Language, read: &Option<ReadDocument>) -> String {
        match read {
            Some(read) => format!(
                "{} · {} · {}, {}",
                read.bank,
                read.number,
                self.when(language, &read.kind),
                self.no_account_with_number
            ),
            None => self.not_recognized.to_string(),
        }
    }

    /// Bank, account and period, or type and date, of a filed document.
    pub fn filing(&self, language: Language, filing: &Filing) -> String {
        let account = filing.account.as_deref().unwrap_or(self.general_documents);
        let when = self.when(language, &filing.kind);
        format!("{} · {account} · {when}", filing.bank)
    }

    /// A statement's period; a bank document's type, if it has one, and
    /// date: "Zinsänderung 25.06.2025".
    fn when(&self, language: Language, kind: &Kind) -> String {
        match kind {
            Kind::Statement(period) => self.period(language, period),
            Kind::BankDocument {
                date,
                document_type: Some(document_type),
            } => format!(
                "{} {}",
                self.document_type_name(*document_type),
                language.format_date(date)
            ),
            Kind::BankDocument { date, .. } => language.format_date(date),
        }
    }

    /// A document as the archive lists it (US-20): "Kontoauszug
    /// 01.01.2025–31.01.2025", "Zinsänderung 25.06.2025" (US-21), or for a
    /// bank document of no type "Bankdokument 20.02.2025".
    pub fn entry(&self, language: Language, kind: &Kind) -> String {
        match kind {
            Kind::Statement(period) => {
                format!("{} {}", self.statement, self.period(language, period))
            }
            Kind::BankDocument {
                document_type: Some(_),
                ..
            } => self.when(language, kind),
            Kind::BankDocument { date, .. } => {
                format!("{} {}", self.bank_document, language.format_date(date))
            }
        }
    }

    /// A bank document's type, by name.
    pub fn document_type_name(&self, document_type: DocumentType) -> &'static str {
        let at = DocumentType::ALL
            .iter()
            .position(|t| *t == document_type)
            .expect("every type is one of all");
        self.document_types[at]
    }

    /// A statement's period: "01.01.2025–31.01.2025", or for a first
    /// statement "bis 31.01.2025".
    pub fn period(&self, language: Language, period: &Period) -> String {
        let end = language.format_date(&period.end);
        match &period.start {
            Some(start) => format!("{}–{end}", language.format_date(start)),
            None => format!("{} {end}", self.until),
        }
    }

    /// How the deployed version compares to the default branch.
    pub fn upstream(&self, upstream: Upstream) -> String {
        match upstream {
            Upstream::Same => self.upstream_same.to_string(),
            Upstream::Newer => self.upstream_newer.to_string(),
            Upstream::Behind { commits } => (self.upstream_behind)(commits),
            Upstream::NotOnGitHub => self.upstream_not_on_github.to_string(),
            Upstream::Unknown => self.upstream_unknown.to_string(),
        }
    }

    /// A group's heading on the overview.
    pub fn group(&self, kind: &GroupKind) -> String {
        match kind {
            GroupKind::Bank(bank) => bank.clone(),
            GroupKind::NoBank => self.no_bank.to_string(),
        }
    }
}

/// A price given as an exact fraction, as `language` writes numbers, to
/// the millionth and with at least two decimals: "126,211", "12,50".
pub fn price_text(language: Language, numerator: i64, denominator: i64) -> String {
    let millionths = i128::from(numerator) * 1_000_000;
    let denominator = i128::from(denominator.max(1));
    let rounded = (millionths + denominator / 2) / denominator;
    let written = language.format_decimal(i64::try_from(rounded).unwrap_or(i64::MAX), 6);
    let mut trimmed = written.as_str();
    while trimmed.ends_with('0') && trimmed.len() - trimmed.find(',').unwrap_or(0) > 3 {
        trimmed = &trimmed[..trimmed.len() - 1];
    }
    trimmed.to_string()
}

/// Units in millionths, as `language` writes numbers, without the decimals
/// they do not need: "16", "2,5".
pub fn units_text(language: Language, units: i64) -> String {
    let written = language.format_decimal(units, 6);
    written
        .trim_end_matches('0')
        .trim_end_matches(',')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_price_is_written_to_the_millionth_with_at_least_two_decimals() {
        assert_eq!(price_text(Language::German, 1_262_110, 10_000), "126,211");
        assert_eq!(price_text(Language::German, 125, 10), "12,50");
        assert_eq!(price_text(Language::Norwegian, 12_345, 10), "1\u{a0}234,50");
        assert_eq!(price_text(Language::German, 1, 3), "0,333333");
    }

    #[test]
    fn the_backups_line_says_how_long_ago_the_last_one_was_or_that_there_was_none() {
        let old = ThingToDo::Backup {
            days_ago: Some(120),
        };
        let none = ThingToDo::Backup { days_ago: None };
        let german = texts(Language::German);
        assert_eq!(german.thing_to_do(&old), "Letzte Sicherung vor 120 Tagen");
        assert_eq!(german.thing_to_do(&none), "Noch keine Sicherung bestätigt");
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            norwegian.thing_to_do(&old),
            "Siste sikkerhetskopi for 120 dager siden"
        );
        assert_eq!(
            norwegian.thing_to_do(&none),
            "Ingen sikkerhetskopi bekreftet ennå"
        );
    }

    #[test]
    fn the_version_lines_say_to_reload_and_how_many_commits_are_not_deployed() {
        let german = texts(Language::German);
        assert_eq!(
            german.thing_to_do(&ThingToDo::Reload),
            "Neue Version da: neu laden"
        );
        assert_eq!(
            german.thing_to_do(&ThingToDo::Deploy { commits: 1 }),
            "1 Commit nicht deployt"
        );
        assert_eq!(
            german.thing_to_do(&ThingToDo::Deploy { commits: 12 }),
            "12 Commits nicht deployt"
        );
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            norwegian.thing_to_do(&ThingToDo::Reload),
            "Ny versjon tilgjengelig: last inn på nytt"
        );
        assert_eq!(
            norwegian.thing_to_do(&ThingToDo::Deploy { commits: 3 }),
            "3 commits ikke deployet"
        );
    }

    #[test]
    fn a_version_is_its_short_commit_and_the_commits_date() {
        let version = Version {
            commit: "0123456789abcdef0123456789abcdef01234567".into(),
            date: "2026-12-19T17:19:59Z".into(),
        };
        let german = texts(Language::German);
        assert_eq!(
            german.version_of(Language::German, Some(&version)),
            "0123456 vom 19.12.2026 um 17:19 UTC"
        );
        assert_eq!(german.version_of(Language::German, None), "unbekannt");
        assert_eq!(
            texts(Language::Norwegian).version_of(Language::Norwegian, Some(&version)),
            "0123456 fra 19.12.2026 kl. 17:19 UTC"
        );
    }

    #[test]
    fn the_comparison_with_github_says_same_newer_behind_by_how_many_or_unknown() {
        let german = texts(Language::German);
        assert_eq!(
            german.upstream(Upstream::Same),
            "Gleich wie der Standard-Branch auf GitHub."
        );
        assert_eq!(
            german.upstream(Upstream::Newer),
            "Neuer als der Standard-Branch auf GitHub."
        );
        assert_eq!(
            german.upstream(Upstream::Behind { commits: 1 }),
            "1 Commit hinter dem Standard-Branch auf GitHub."
        );
        assert_eq!(
            german.upstream(Upstream::Behind { commits: 4 }),
            "4 Commits hinter dem Standard-Branch auf GitHub."
        );
        assert_eq!(
            german.upstream(Upstream::NotOnGitHub),
            "Der Commit ist nicht auf GitHub."
        );
        assert_eq!(
            german.upstream(Upstream::Unknown),
            "GitHub konnte nicht gefragt werden."
        );
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            norwegian.upstream(Upstream::Behind { commits: 2 }),
            "2 commits bak standardgrenen på GitHub."
        );
        assert_eq!(
            norwegian.upstream(Upstream::Unknown),
            "Kunne ikke spørre GitHub."
        );
    }

    #[test]
    fn an_upload_line_says_where_the_file_is_filed_or_why_not() {
        let filing = |start: Option<&str>, account: Option<&str>| Filing {
            bank: "DNB".into(),
            account: account.map(Into::into),
            kind: Kind::Statement(Period {
                start: start.map(Into::into),
                end: "2025-01-31".into(),
            }),
        };
        let german = texts(Language::German);
        assert_eq!(
            german.outcome(
                Language::German,
                &Outcome::Filed(filing(Some("2025-01-01"), Some("DNB brukskonto")))
            ),
            "Abgelegt: DNB · DNB brukskonto · 01.01.2025–31.01.2025"
        );
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            norwegian.outcome(
                Language::Norwegian,
                &Outcome::AlreadyThere {
                    place: Place::Filed(filing(None, None)),
                    file: "januar.pdf".into()
                }
            ),
            "Finnes allerede som januar.pdf: DNB · Generelle dokumenter · til 31.01.2025"
        );
        assert_eq!(
            german.outcome(
                Language::German,
                &Outcome::Filed(Filing {
                    bank: "DNB".into(),
                    account: Some("DNB brukskonto".into()),
                    kind: Kind::bank_document("2025-02-20", None),
                })
            ),
            "Abgelegt: DNB · DNB brukskonto · 20.02.2025"
        );
        assert_eq!(
            german.outcome(Language::German, &Outcome::Refused(Refusal::NotPdf)),
            "Abgelehnt: keine PDF"
        );
        assert_eq!(
            german.outcome(Language::German, &Outcome::Refused(Refusal::ZipInZip)),
            "Abgelehnt: eine Zip in der Zip, nicht gelesen"
        );
    }

    fn dkb_read() -> ReadDocument {
        ReadDocument {
            bank: "DKB".into(),
            number: "1012345678".into(),
            kind: Kind::Statement(Period {
                start: Some("2023-07-05".into()),
                end: "2023-10-04".into(),
            }),
        }
    }

    #[test]
    fn a_bank_document_says_what_type_it_is_in_either_language() {
        let interest = Kind::bank_document("2025-06-25", Some(DocumentType::InterestChange));
        let german = texts(Language::German);
        assert_eq!(
            german.entry(Language::German, &interest),
            "Zinsänderung 25.06.2025"
        );
        assert_eq!(
            german.outcome(
                Language::German,
                &Outcome::Filed(Filing {
                    bank: "DNB".into(),
                    account: Some("DNB Sparekonto".into()),
                    kind: interest.clone(),
                })
            ),
            "Abgelegt: DNB · DNB Sparekonto · Zinsänderung 25.06.2025"
        );
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            norwegian.outcome(
                Language::Norwegian,
                &Outcome::ToFile(Some(ReadDocument {
                    bank: "DNB".into(),
                    number: "1234.70.22223".into(),
                    kind: Kind::bank_document("2024-07-10", Some(DocumentType::Letter)),
                }))
            ),
            "Til arkivering: DNB · 1234.70.22223 · Brev 10.07.2024, ingen konto med dette nummeret"
        );
        for language in [Language::German, Language::Norwegian] {
            let names: std::collections::HashSet<_> =
                texts(language).document_types.into_iter().collect();
            assert_eq!(names.len(), DocumentType::ALL.len(), "{language:?}");
        }
    }

    #[test]
    fn a_document_kept_to_file_says_so_and_what_the_app_read_of_it() {
        let german = texts(Language::German);
        assert_eq!(
            german.outcome(Language::German, &Outcome::ToFile(None)),
            "Zum Ablegen: nicht erkannt"
        );
        assert_eq!(
            german.outcome(Language::German, &Outcome::ToFile(Some(dkb_read()))),
            "Zum Ablegen: DKB · 1012345678 · 05.07.2023–04.10.2023, kein Konto mit dieser Nummer"
        );
        assert_eq!(
            german.outcome(
                Language::German,
                &Outcome::AlreadyThere {
                    place: Place::ToFile(None),
                    file: "brev.pdf".into()
                }
            ),
            "Schon vorhanden als brev.pdf: zum Ablegen"
        );
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            norwegian.outcome(Language::Norwegian, &Outcome::ToFile(None)),
            "Til arkivering: ikke gjenkjent"
        );
        assert_eq!(
            norwegian.outcome(Language::Norwegian, &Outcome::ToFile(Some(dkb_read()))),
            "Til arkivering: DKB · 1012345678 · 05.07.2023–04.10.2023, ingen konto med dette nummeret"
        );
        assert_eq!(
            norwegian.outcome(
                Language::Norwegian,
                &Outcome::AlreadyThere {
                    place: Place::ToFile(Some(dkb_read())),
                    file: "dkb.pdf".into()
                }
            ),
            "Finnes allerede som dkb.pdf: til arkivering"
        );
    }

    #[test]
    fn the_line_of_the_documents_to_file_says_how_many() {
        let german = texts(Language::German);
        assert_eq!(
            german.thing_to_do(&ThingToDo::ToFile { documents: 1 }),
            "1 Dokument abzulegen"
        );
        assert_eq!(
            german.thing_to_do(&ThingToDo::ToFile { documents: 7 }),
            "7 Dokumente abzulegen"
        );
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            norwegian.thing_to_do(&ThingToDo::ToFile { documents: 1 }),
            "1 dokument å arkivere"
        );
        assert_eq!(
            norwegian.thing_to_do(&ThingToDo::ToFile { documents: 7 }),
            "7 dokumenter å arkivere"
        );
    }

    #[test]
    fn a_document_of_the_archive_says_what_it_is_and_when_it_is_of() {
        let statement = Kind::Statement(Period {
            start: Some("2025-01-01".into()),
            end: "2025-01-31".into(),
        });
        let german = texts(Language::German);
        assert_eq!(
            german.entry(Language::German, &statement),
            "Kontoauszug 01.01.2025–31.01.2025"
        );
        assert_eq!(
            german.entry(Language::German, &Kind::bank_document("2025-02-20", None)),
            "Bankdokument 20.02.2025"
        );
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            norwegian.entry(
                Language::Norwegian,
                &Kind::Statement(Period {
                    start: None,
                    end: "2025-01-31".into()
                })
            ),
            "Kontoutskrift til 31.01.2025"
        );
        assert_eq!((german.documents)(1), "1 Dokument");
        assert_eq!((norwegian.documents)(12), "12 dokumenter");
    }

    #[test]
    fn an_imported_statements_line_says_how_many_transactions_it_added_or_why_none() {
        let filing = Filing {
            bank: "DNB".into(),
            account: Some("DNB brukskonto".into()),
            kind: Kind::Statement(Period {
                start: Some("2025-01-01".into()),
                end: "2025-01-31".into(),
            }),
        };
        let german = texts(Language::German);
        assert_eq!(
            german.outcome(
                Language::German,
                &Outcome::Imported {
                    filing: filing.clone(),
                    transactions: 18
                }
            ),
            "Abgelegt: DNB · DNB brukskonto · 01.01.2025–31.01.2025 · 18 Buchungen importiert"
        );
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            norwegian.outcome(
                Language::Norwegian,
                &Outcome::NotImported {
                    filing,
                    problem: ImportProblem::Line("01.01.25 O3.01.25 Visa".into())
                }
            ),
            "Arkivert, ikke importert: DNB · DNB brukskonto · 01.01.2025–31.01.2025 · \
             linje ikke forstått: 01.01.25 O3.01.25 Visa"
        );
        assert_eq!(
            german.thing_to_do(&ThingToDo::NotImported { statements: 2 }),
            "2 Kontoauszüge nicht importiert"
        );
        assert_eq!(
            norwegian.thing_to_do(&ThingToDo::NotImported { statements: 1 }),
            "1 kontoutskrift ikke importert"
        );
    }

    #[test]
    fn the_transactions_to_review_say_how_many() {
        let german = texts(Language::German);
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            german.thing_to_do(&ThingToDo::ToReview { transactions: 1 }),
            "1 Buchung zu prüfen"
        );
        assert_eq!(
            german.thing_to_do(&ThingToDo::ToReview { transactions: 12 }),
            "12 Buchungen zu prüfen"
        );
        assert_eq!(
            norwegian.thing_to_do(&ThingToDo::ToReview { transactions: 1 }),
            "1 transaksjon å gå gjennom"
        );
        assert_eq!(
            norwegian.thing_to_do(&ThingToDo::ToReview { transactions: 3 }),
            "3 transaksjoner å gå gjennom"
        );
        assert_eq!(
            german.thing_to_do(&ThingToDo::NoExchangeRate),
            "Wechselkurse nicht abrufbar: Umbuchungen zwischen Währungen warten"
        );
        assert_eq!(
            norwegian.thing_to_do(&ThingToDo::NoExchangeRate),
            "Valutakurser kunne ikke hentes: overføringer mellom valutaer venter"
        );
        let no_prices = ThingToDo::NoPrices {
            securities: vec![
                NoPrice {
                    security: "Bouvet".into(),
                    reason: NoPriceReason::Failed,
                },
                NoPrice {
                    security: "UniGlobal".into(),
                    reason: NoPriceReason::NotFound,
                },
                NoPrice {
                    security: "Fonds A".into(),
                    reason: NoPriceReason::NoIsin,
                },
            ],
        };
        assert_eq!(
            german.thing_to_do(&no_prices),
            "Kurse nicht abrufbar: Bouvet (Abruf fehlgeschlagen), UniGlobal (bei Yahoo Finance nicht gefunden), Fonds A (ohne ISIN)"
        );
        assert_eq!(
            norwegian.thing_to_do(&no_prices),
            "Kurser kunne ikke hentes: Bouvet (henting feilet), UniGlobal (ikke funnet hos Yahoo Finance), Fonds A (uten ISIN)"
        );
        assert_eq!((german.confirm)("Strom", 3), "Strom bestätigen (3)");
        assert_eq!((norwegian.confirm)("Strøm", 1), "Bekreft Strøm (1)");
    }

    #[test]
    fn flagged_statements_say_how_many_and_why() {
        let german = texts(Language::German);
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            german.thing_to_do(&ThingToDo::Flagged { statements: 2 }),
            "2 Kontoauszüge markiert"
        );
        assert_eq!(
            norwegian.thing_to_do(&ThingToDo::Flagged { statements: 1 }),
            "1 kontoutskrift flagget"
        );
        let suspect = Suspect {
            date: "2025-01-13".into(),
            statement_text: Some("Overføring\nOla Hansen".into()),
            amount: my_money_types::Money {
                currency: "NOK".into(),
                amount: -50_00,
            },
        };
        assert_eq!(
            german.misread(Language::German, &Misread::ReadTwice(suspect.clone())),
            "wahrscheinlich doppelt gelesen: 13.01.2025 · Overføring Ola Hansen · -50,00\u{a0}NOK"
        );
        assert_eq!(
            norwegian.misread(Language::Norwegian, &Misread::WrongSign(suspect.clone())),
            format!(
                "trolig lest med feil fortegn: 13.01.2025 · Overføring Ola Hansen · {}",
                Language::Norwegian.format_money(-50_00, "NOK")
            )
        );
        assert_eq!(
            german.misread(Language::German, &Misread::NotRead),
            "wahrscheinlich eine Buchung nicht gelesen"
        );
        let missing = Gap::Missing {
            days: Some(Period {
                start: Some("2025-02-01".into()),
                end: "2025-02-28".into(),
            }),
            numbers: Some(Numbers { first: 2, last: 2 }),
        };
        assert_eq!(
            german.gap(Language::German, &missing),
            "Kontoauszug fehlt: 01.02.2025–28.02.2025 · Nr. 2"
        );
        assert_eq!(
            norwegian.gap(Language::Norwegian, &Gap::Overlap),
            "periodene overlapper"
        );
        assert!(
            german
                .in_kmymoney(Language::German, &suspect)
                .starts_with("wahrscheinlich in KMyMoney: 13.01.2025 · ")
        );
    }

    #[test]
    fn statements_missing_say_where_and_how_many() {
        let german = texts(Language::German);
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            german.thing_to_do(&ThingToDo::Missing { statements: 3 }),
            "3 Kontoauszüge fehlen wahrscheinlich"
        );
        assert_eq!(
            norwegian.thing_to_do(&ThingToDo::Missing { statements: 1 }),
            "1 kontoutskrift mangler trolig"
        );
        let gap = Missing::Gap {
            days: Some(Period {
                start: Some("2025-02-01".into()),
                end: "2025-03-31".into(),
            }),
            numbers: Some(Numbers { first: 2, last: 3 }),
        };
        assert_eq!(
            german.missing(Language::German, &gap, 2),
            "01.02.2025–31.03.2025 · Nr. 2–3 · 2 Kontoauszüge"
        );
        let skipped = Missing::Gap {
            days: None,
            numbers: Some(Numbers { first: 7, last: 7 }),
        };
        assert_eq!(
            norwegian.missing(Language::Norwegian, &skipped, 1),
            "nr. 7 · 1 kontoutskrift"
        );
        let overdue = Missing::Overdue {
            since: "2025-11-01".into(),
        };
        assert_eq!(
            german.missing(Language::German, &overdue, 1),
            "keiner seit 01.11.2025 · 1 Kontoauszug"
        );
        assert_eq!(
            norwegian.missing(Language::Norwegian, &overdue, 2),
            "ingen siden 01.11.2025 · 2 kontoutskrifter"
        );
    }

    #[test]
    fn a_statement_set_aside_says_which_statement_replaces_or_overlaps_it() {
        let filing = Filing {
            bank: "DNB".into(),
            account: Some("DNB brukskonto".into()),
            kind: Kind::Statement(Period {
                start: Some("2025-01-01".into()),
                end: "2025-01-31".into(),
            }),
        };
        let other = OtherStatement {
            id: 7,
            period: Period {
                start: Some("2024-12-01".into()),
                end: "2025-01-31".into(),
            },
        };
        let german = texts(Language::German);
        assert_eq!(
            german.outcome(
                Language::German,
                &Outcome::Replaced {
                    filing: filing.clone(),
                    by: other.clone()
                }
            ),
            "Abgelegt: DNB · DNB brukskonto · 01.01.2025–31.01.2025 · \
             ersetzt durch den Kontoauszug 01.12.2024–31.01.2025"
        );
        assert_eq!(
            german.import_problem(Language::German, &ImportProblem::Overlaps(other.clone())),
            "überschneidet sich mit dem Kontoauszug 01.12.2024–31.01.2025"
        );
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            norwegian.outcome(
                Language::Norwegian,
                &Outcome::Replaced {
                    filing,
                    by: other.clone()
                }
            ),
            "Arkivert: DNB · DNB brukskonto · 01.01.2025–31.01.2025 · \
             erstattet av kontoutskriften 01.12.2024–31.01.2025"
        );
        assert_eq!(
            norwegian.import_problem(Language::Norwegian, &ImportProblem::Overlaps(other)),
            "overlapper med kontoutskriften 01.12.2024–31.01.2025"
        );
    }

    #[test]
    fn a_statement_not_continuing_the_one_before_names_it() {
        let previous = OtherStatement {
            id: 7,
            period: Period {
                start: Some("2025-01-01".into()),
                end: "2025-01-31".into(),
            },
        };
        assert_eq!(
            texts(Language::German).does_not_continue(Language::German, &previous),
            "Anfangssaldo ist nicht der Endsaldo des Kontoauszugs 01.01.2025–31.01.2025"
        );
        assert_eq!(
            texts(Language::Norwegian).does_not_continue(Language::Norwegian, &previous),
            "Inngående saldo er ikke utgående saldo på kontoutskriften 01.01.2025–31.01.2025"
        );
    }

    #[test]
    fn statements_to_read_again_are_a_line_and_say_what_changed() {
        use my_money_types::{
            Facts, Interpretation, ReadTransaction, StatementChange, ToReadAgain,
        };
        let german = texts(Language::German);
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            german.thing_to_do(&ThingToDo::ReadAgain(ToReadAgain {
                banks: vec!["N26".into()],
                statements: 43
            })),
            "N26 besser gelesen: 43 Kontoauszüge neu zu lesen"
        );
        assert_eq!(
            norwegian.thing_to_do(&ThingToDo::ReadAgain(ToReadAgain {
                banks: vec!["DNB".into(), "N26".into()],
                statements: 1
            })),
            "DNB, N26 leses bedre: 1 kontoutskrift å lese på nytt"
        );
        let card = |amount| ReadTransaction {
            date: "2025-01-03".into(),
            amount,
            currency: "NOK".into(),
            statement_text: Some("Visa\nVipps:troms Billett".into()),
            facts: Facts::default(),
        };
        assert_eq!(
            german.statement_change(
                Language::German,
                &StatementChange::Changed {
                    was: card(-430),
                    now: card(-4300)
                }
            ),
            "Korrigiert (Betrag): 03.01.2025 -4,30\u{a0}NOK Visa → 03.01.2025 -43,00\u{a0}NOK Visa"
        );
        assert_eq!(
            norwegian.statement_change(
                Language::Norwegian,
                &StatementChange::Gone {
                    transaction: card(-430),
                    interpretation: Some(Interpretation {
                        payee: Some("Troms fylkestrafikk".into()),
                        categories: vec!["Transport › Buss".into()],
                    })
                }
            ),
            "Borte: 03.01.2025 −4,30\u{a0}NOK Visa · hadde Troms fylkestrafikk, Transport › Buss"
        );
    }

    #[test]
    fn a_total_missing_rates_names_their_currencies_and_one_complete_says_nothing() {
        let missing = ["EUR".to_string(), "SEK".to_string()];
        assert_eq!(
            texts(Language::German).rates_missing(&missing).as_deref(),
            Some("Ohne EUR, SEK: kein Wechselkurs von Norges Bank.")
        );
        assert_eq!(
            texts(Language::Norwegian)
                .rates_missing(&missing[1..])
                .as_deref(),
            Some("Uten SEK: ingen valutakurs fra Norges Bank.")
        );
        assert_eq!(texts(Language::German).rates_missing(&[]), None);
    }
}
