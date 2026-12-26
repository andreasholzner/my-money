//! The archive's behaviour, through its interface alone (ADR-0009): a
//! ledger in a temporary folder, changed only through the archive's and the
//! accounts' own operations.

use my_money_types::{DocumentType, Filing, FilingProblem, Kind, Period, ReadDocument};
use sha2::{Digest, Sha256};

use super::{NotDone, Placed, Recorded, Source, Where};
use crate::ledger::Ledger;
use crate::recognition;
use crate::test_app::{accounts, bank_document, changed, document_sample, history, sample};

/// A ledger over `accounts` in a folder of its own, which goes with it.
async fn ledger(accounts: Vec<crate::history::Account>) -> (Ledger, tempfile::TempDir) {
    let data = tempfile::tempdir().unwrap();
    let ledger = Ledger::open(data.path()).await.unwrap();
    crate::conversion::put(&ledger, &history(accounts))
        .await
        .unwrap();
    (ledger, data)
}

/// The accounts without DKB's number, so its documents wait to be filed.
fn without_dkb() -> Vec<crate::history::Account> {
    let mut accounts = accounts();
    accounts[3].number = None;
    accounts[3].iban = None;
    accounts
}

/// Records the upload of `bytes` as `file`, as the recognizer reads it.
async fn upload(ledger: &Ledger, file: &str, bytes: &[u8]) -> Recorded {
    let sha256 = Sha256::digest(bytes).to_vec();
    let recognized = recognition::recognize(bytes, file);
    let source = Source::Upload {
        file,
        bytes,
        sha256: &sha256,
    };
    ledger
        .change(async |ledger| super::record(ledger, source, recognized.as_ref()).await)
        .await
        .unwrap()
}

/// The document an upload was recorded as, or found as already there.
fn placed(recorded: Recorded) -> Placed {
    match recorded {
        Recorded::AlreadyThere(placed) | Recorded::Recorded { placed, .. } => placed,
    }
}

/// The id of the account named `name`.
async fn account(ledger: &Ledger, name: &str) -> i64 {
    crate::account_number::accounts(ledger)
        .await
        .unwrap()
        .into_iter()
        .find(|account| account.name == name)
        .unwrap()
        .id
}

/// The files in the archive, by path.
fn files(data: &tempfile::TempDir) -> Vec<String> {
    let archive = data.path().join(crate::ledger::ARCHIVE_SUBDIR);
    let mut files: Vec<String> = walk(&archive)
        .into_iter()
        .map(|path| {
            path.strip_prefix(&archive)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    files.sort();
    files
}

fn walk(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(folder)
        .unwrap()
        .flat_map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

fn statement(bank: &str, account: Option<&str>, start: &str, end: &str) -> Filing {
    Filing {
        bank: bank.into(),
        account: account.map(Into::into),
        kind: Kind::Statement(Period {
            start: Some(start.into()),
            end: end.into(),
        }),
    }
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

#[tokio::test]
async fn a_document_is_placed_by_what_it_prints_or_else_waits_in_the_list() {
    let (ledger, data) = ledger(without_dkb()).await;
    let current = account(&ledger, "DNB brukskonto").await;
    let savings = account(&ledger, "DNB Sparekonto Pluss").await;

    let mut places = Vec::new();
    for (file, bytes) in [
        ("januar.pdf", sample("dnb-current")),
        ("dkb.pdf", sample("dkb-new")),
        ("rente.pdf", document_sample("dnb-interest-change")),
        ("årsoppgave.pdf", document_sample("dnb-tax-summary")),
        ("fastrente.pdf", document_sample("dnb-letter")),
        ("brev.pdf", bank_document()),
    ] {
        places.push(placed(upload(&ledger, file, &bytes).await).place);
    }

    assert_eq!(
        places,
        vec![
            // Under the account with its number.
            Where::Filed {
                filing: statement("DNB", Some("DNB brukskonto"), "2025-01-01", "2025-01-31"),
                account: Some(current),
            },
            // A number no account has: in the list, with what was read.
            Where::ToFile {
                read: Some(dkb_read()),
                was: None,
            },
            Where::Filed {
                filing: Filing {
                    bank: "DNB".into(),
                    account: Some("DNB Sparekonto Pluss".into()),
                    kind: Kind::bank_document("2025-06-25", Some(DocumentType::InterestChange)),
                },
                account: Some(savings),
            },
            // A bank document of no account: under its bank.
            Where::Filed {
                filing: Filing {
                    bank: "DNB".into(),
                    account: None,
                    kind: Kind::bank_document("2024-12-31", Some(DocumentType::TaxSummary)),
                },
                account: None,
            },
            Where::ToFile {
                read: Some(ReadDocument {
                    bank: "DNB".into(),
                    number: "1234.70.22223".into(),
                    kind: Kind::bank_document("2024-07-10", Some(DocumentType::Letter)),
                }),
                was: None,
            },
            // Not recognized.
            Where::ToFile {
                read: None,
                was: None,
            },
        ]
    );
    assert_eq!(super::to_file(&ledger).await.unwrap().len(), 3);
    assert_eq!(super::filed(&ledger).await.unwrap().len(), 3);
    assert_eq!(files(&data).len(), 6);
    ledger.close().await.unwrap();
}

#[tokio::test]
async fn ing_dibas_documents_are_placed_under_its_accounts_its_depot_and_itself() {
    let mut accounts = accounts();
    accounts.push(crate::test_app::account(
        "Diba Giro",
        "ING Diba",
        Some("0123456789"),
    ));
    accounts.push(crate::test_app::account(
        "DiBa Depot",
        "ING Diba",
        Some("1234567890"),
    ));
    let (ledger, _data) = ledger(accounts).await;
    let giro = account(&ledger, "Diba Giro").await;
    let depot = account(&ledger, "DiBa Depot").await;

    let mut places = Vec::new();
    for (file, bytes) in [
        (
            "Girokonto_0123456789_Kontoauszug_20210301.pdf",
            sample("ing-giro"),
        ),
        (
            "Direkt_Depot_1234567890_Abrechnung_Kauf_20160216.pdf",
            document_sample("ing-trade-settlement"),
        ),
        // It prints no date: its file's name dates it (US-79).
        ("Information_20161215.pdf", document_sample("ing-letter")),
    ] {
        places.push(placed(upload(&ledger, file, &bytes).await).place);
    }

    assert_eq!(
        places,
        vec![
            Where::Filed {
                filing: statement("ING Diba", Some("Diba Giro"), "2021-02-01", "2021-02-28"),
                account: Some(giro),
            },
            Where::Filed {
                filing: Filing {
                    bank: "ING Diba".into(),
                    account: Some("DiBa Depot".into()),
                    kind: Kind::bank_document("2016-02-16", Some(DocumentType::TransactionNotice)),
                },
                account: Some(depot),
            },
            Where::Filed {
                filing: Filing {
                    bank: "ING Diba".into(),
                    account: None,
                    kind: Kind::bank_document("2016-12-15", Some(DocumentType::Letter)),
                },
                account: None,
            },
        ]
    );
    ledger.close().await.unwrap();
}

#[tokio::test]
async fn hypovereinsbanks_documents_are_placed_under_its_giro_and_itself() {
    let mut accounts = accounts();
    accounts.push(crate::history::Account {
        iban: Some("DE12700202700612345678".into()),
        ..crate::test_app::account("HVB Giro", "HypoVereinsbank", Some("612345678"))
    });
    let (ledger, _data) = ledger(accounts).await;
    let giro = account(&ledger, "HVB Giro").await;

    let mut places = Vec::new();
    for (file, bytes) in [
        (
            "612345678_Kontoauszug_20070822.pdf",
            sample("hvb-giro-2007"),
        ),
        (
            "612345678_Kontoauszug_20181201.pdf",
            sample("hvb-giro-2018"),
        ),
        (
            "Kundeninformation_(923240).PDF",
            document_sample("hvb-letter"),
        ),
    ] {
        places.push(placed(upload(&ledger, file, &bytes).await).place);
    }

    assert_eq!(
        places,
        vec![
            Where::Filed {
                filing: statement(
                    "HypoVereinsbank",
                    Some("HVB Giro"),
                    "2007-07-28",
                    "2007-08-20"
                ),
                account: Some(giro),
            },
            Where::Filed {
                filing: statement(
                    "HypoVereinsbank",
                    Some("HVB Giro"),
                    "2018-11-01",
                    "2018-11-30"
                ),
                account: Some(giro),
            },
            Where::Filed {
                filing: Filing {
                    bank: "HypoVereinsbank".into(),
                    account: None,
                    kind: Kind::bank_document("2017-03-02", Some(DocumentType::Letter)),
                },
                account: None,
            },
        ]
    );
    ledger.close().await.unwrap();
}

#[tokio::test]
async fn documents_of_1822direkt_are_placed_under_its_tagesgeld_account_by_iban_and_itself() {
    let mut accounts = accounts();
    // As KMyMoney has it: by its IBAN alone.
    accounts.push(crate::history::Account {
        iban: Some("DE12500502010123456789".into()),
        ..crate::test_app::account("1822-direkt", "1822direkt", None)
    });
    let (ledger, _data) = ledger(accounts).await;
    let tagesgeld = account(&ledger, "1822-direkt").await;

    let mut places = Vec::new();
    for (file, bytes) in [
        ("mega_200801.pdf", sample("1822-mega-2008")),
        ("Kontoauszug_201501.pdf", sample("1822-2014")),
        (
            "zinsanpassung20070401c1.pdf",
            document_sample("1822-interest-change"),
        ),
    ] {
        places.push(placed(upload(&ledger, file, &bytes).await).place);
    }

    assert_eq!(
        places,
        vec![
            Where::Filed {
                filing: statement(
                    "1822direkt",
                    Some("1822-direkt"),
                    "2008-01-01",
                    "2008-01-31"
                ),
                account: Some(tagesgeld),
            },
            Where::Filed {
                filing: statement(
                    "1822direkt",
                    Some("1822-direkt"),
                    "2014-12-30",
                    "2015-01-31"
                ),
                account: Some(tagesgeld),
            },
            Where::Filed {
                filing: Filing {
                    bank: "1822direkt".into(),
                    account: None,
                    kind: Kind::bank_document("2007-03-27", Some(DocumentType::InterestChange)),
                },
                account: None,
            },
        ]
    );
    ledger.close().await.unwrap();
}

#[tokio::test]
async fn statements_of_the_small_senders_are_placed_by_iban_or_by_number_where_they_print_none() {
    let mut accounts = accounts();
    // As KMyMoney has them: BHW's by its IBAN, ATB's by its number alone.
    accounts.push(crate::history::Account {
        iban: Some("DE12254102001234567801".into()),
        ..crate::test_app::account("BHW Dispo maXX", "BHW Bausparkasse", None)
    });
    accounts.push(crate::test_app::account(
        "ATB",
        "ATB",
        Some("9001123456100"),
    ));
    // KMyMoney has neither a bank nor a number for it.
    accounts.push(crate::history::Account {
        bank: None,
        ..crate::test_app::account("Postbank Girokonto", "", None)
    });
    let (ledger, data) = ledger(accounts).await;
    let bhw = account(&ledger, "BHW Dispo maXX").await;
    let atb = account(&ledger, "ATB").await;

    let mut places = Vec::new();
    for (file, bytes) in [
        ("BHW_Jahreskontoauszug_2021.pdf", sample("bhw-2021")),
        ("transactions_2018.pdf", sample("atb-transactions")),
        ("kontoauszug_08.02.2007.pdf", sample("postbank")),
    ] {
        places.push(placed(upload(&ledger, file, &bytes).await).place);
    }

    assert_eq!(
        places,
        vec![
            Where::Filed {
                filing: statement(
                    "BHW Bausparkasse",
                    Some("BHW Dispo maXX"),
                    "2021-01-01",
                    "2021-12-31"
                ),
                account: Some(bhw),
            },
            Where::Filed {
                filing: statement("ATB", Some("ATB"), "2018-01-01", "2018-12-31"),
                account: Some(atb),
            },
            // Until the owner gives the account its number in KMyMoney.
            Where::ToFile {
                read: Some(ReadDocument {
                    bank: "Postbank".into(),
                    number: "0123456789".into(),
                    kind: Kind::Statement(Period {
                        start: None,
                        end: "2007-02-07".into(),
                    }),
                }),
                was: None,
            },
        ]
    );
    // By its number, as it prints no IBAN.
    assert!(
        files(&data).contains(&"ATB/9001123456100/2018-01-01_2018-12-31.pdf".to_string()),
        "{:?}",
        files(&data)
    );
    // The same statement again is already there, by its number.
    let mut again = sample("atb-transactions");
    again.extend_from_slice(b"\n% uploaded again\n");
    assert!(matches!(
        upload(&ledger, "again.pdf", &again).await,
        Recorded::AlreadyThere(_)
    ));
    ledger.close().await.unwrap();
}

#[tokio::test]
async fn documents_of_the_small_senders_are_placed_under_the_depot_they_name_or_the_bank() {
    let mut accounts = accounts();
    accounts.push(crate::history::Account {
        depot: true,
        ..crate::test_app::account("UniProfiRente", "Union Investment", Some("12345678"))
    });
    let (ledger, _data) = ledger(accounts).await;
    let depot = account(&ledger, "UniProfiRente").await;

    let mut places = Vec::new();
    for (file, bytes) in [
        (
            "2023-01-12 Jahresdepotauszug 2022 - UnionDepot 12345678.pdf",
            document_sample("union-depot-report"),
        ),
        (
            "2024-01-15 Beholdningsoversikt.pdf",
            document_sample("storebrand-depot-report"),
        ),
    ] {
        places.push(placed(upload(&ledger, file, &bytes).await).place);
    }

    assert_eq!(
        places,
        vec![
            Where::Filed {
                filing: Filing {
                    bank: "Union Investment".into(),
                    account: Some("UniProfiRente".into()),
                    kind: Kind::bank_document("2022-12-31", Some(DocumentType::DepotReport)),
                },
                account: Some(depot),
            },
            Where::Filed {
                filing: Filing {
                    bank: "Storebrand".into(),
                    account: None,
                    kind: Kind::bank_document("2024-01-04", Some(DocumentType::DepotReport)),
                },
                account: None,
            },
        ]
    );
    ledger.close().await.unwrap();
}

#[tokio::test]
async fn an_upload_is_already_there_as_the_same_bytes_or_statement_a_bank_document_only_as_its_bytes()
 {
    let (ledger, data) = ledger(accounts()).await;
    upload(&ledger, "januar.pdf", &sample("dnb-current")).await;
    upload(
        &ledger,
        "rente.pdf",
        &document_sample("dnb-interest-change"),
    )
    .await;
    // The same statement downloaded again: other bytes, the same account
    // and period.
    let again = changed("dnb-current", "Blaa Rock Cafe", "Blaa Rock Kafe");
    let mut other = document_sample("dnb-interest-change");
    let at = other.windows(4).position(|w| w == b"2,50").unwrap();
    other[at..at + 4].copy_from_slice(b"2,60");

    let already = |recorded: &Recorded| match recorded {
        Recorded::AlreadyThere(placed) => Some(placed.document.uploaded_name.clone()),
        Recorded::Recorded { .. } => None,
    };
    for (file, bytes, there) in [
        ("januar kopi.pdf", sample("dnb-current"), Some("januar.pdf")),
        ("januar igjen.pdf", again, Some("januar.pdf")),
        (
            "rente kopi.pdf",
            document_sample("dnb-interest-change"),
            Some("rente.pdf"),
        ),
        ("rente 2.pdf", other, None),
        // Another period of the same account is a statement of its own.
        ("dkb.pdf", sample("dkb-old"), None),
        (
            "dkb lenger.pdf",
            changed("dkb-old", "bis 24.01.2023", "bis 26.01.2023"),
            None,
        ),
    ] {
        let recorded = upload(&ledger, file, &bytes).await;
        assert_eq!(already(&recorded).as_deref(), there, "{file}");
    }

    assert_eq!(
        files(&data),
        vec![
            "DKB/DE22120300001012345678/2022-12-31_2023-01-24.pdf",
            "DKB/DE22120300001012345678/2022-12-31_2023-01-26.pdf",
            "DNB/12346011112/2025-06-25_interest_change-2.pdf",
            "DNB/12346011112/2025-06-25_interest_change.pdf",
            "DNB/NO1212345678903/2025-01-01_2025-01-31.pdf",
        ]
    );
    ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_document_read_again_moves_only_when_read_otherwise_and_into_the_list_when_not_recognized()
 {
    let (ledger, data) = ledger(accounts()).await;
    let id = placed(upload(&ledger, "dkb.pdf", &sample("dkb-new")).await)
        .document
        .id;
    let again = async |bytes: &[u8]| {
        let recognized = recognition::recognize(bytes, "dkb.pdf");
        ledger
            .change(async |ledger| {
                let document = super::placed(ledger, id).await?.unwrap().document;
                super::record(ledger, Source::Archived(&document), recognized.as_ref()).await
            })
            .await
            .unwrap()
    };

    // Read as it was: nothing changes.
    let Recorded::Recorded { changed: false, .. } = again(&sample("dkb-new")).await else {
        panic!("read otherwise");
    };
    // Read with another period: it moves there.
    let longer = changed("dkb-new", "04.10.2023 um", "06.10.2023 um");
    let Recorded::Recorded {
        changed: true,
        placed,
    } = again(&longer).await
    else {
        panic!("not read otherwise");
    };
    assert_eq!(
        placed.filed().unwrap().0,
        &statement("DKB", Some("DKB-Cash"), "2023-07-05", "2023-10-06")
    );
    assert_eq!(
        files(&data),
        vec!["DKB/DE22120300001012345678/2023-07-05_2023-10-06.pdf"]
    );
    // Not recognized any more: into the list, telling how it was filed.
    let Recorded::Recorded {
        changed: true,
        placed,
    } = again(b"%PDF-1.4 nothing").await
    else {
        panic!("not read otherwise");
    };
    assert!(matches!(
        placed.place,
        Where::ToFile { read: None, was: Some(Filing { ref bank, .. }) } if bank == "DKB"
    ));
    assert!(files(&data)[0].starts_with("to-file/"));
    ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_document_is_filed_by_hand_sent_back_and_deleted_only_from_where_it_may_be() {
    let (ledger, data) = ledger(without_dkb()).await;
    let letter = placed(upload(&ledger, "brev.pdf", &bank_document()).await)
        .document
        .id;
    let statement = placed(upload(&ledger, "dkb.pdf", &sample("dkb-new")).await)
        .document
        .id;
    let current = account(&ledger, "DNB brukskonto").await;
    let kind = Kind::bank_document("2025-02-20", None);
    let by_hand = async |id: i64, account: Option<&str>| {
        let kind = kind.clone();
        ledger
            .change(async |ledger| super::file_by_hand(ledger, id, "DNB", account, kind).await)
            .await
            .unwrap()
    };
    let send_back = async |id: i64| {
        ledger
            .change(async |ledger| super::send_back(ledger, id).await)
            .await
            .unwrap()
    };
    let delete = async |id: i64| {
        ledger
            .change(async |ledger| super::delete(ledger, id).await)
            .await
            .unwrap()
    };
    let invalid = Err(NotDone::Problem(FilingProblem::Invalid));

    // A statement the app recognized is filed by what it prints.
    assert_eq!(by_hand(statement, None).await, invalid);
    assert_eq!(by_hand(letter, Some("Kein Konto")).await, invalid);
    assert_eq!(by_hand(9999, None).await, Err(NotDone::NoSuchDocument));
    // Not sent back from the list, nor deleted once filed.
    assert_eq!(send_back(letter).await, Err(NotDone::NotThere));
    assert_eq!(by_hand(letter, Some("DNB brukskonto")).await, Ok(()));
    assert_eq!(delete(letter).await, Err(NotDone::NotThere));
    let filed = super::placed(&ledger, letter).await.unwrap().unwrap();
    assert_eq!(filed.account(), Some(current));

    assert_eq!(send_back(letter).await, Ok(()));
    let sent_back = super::placed(&ledger, letter).await.unwrap().unwrap();
    assert_eq!(
        sent_back.place,
        Where::ToFile {
            read: None,
            was: Some(Filing {
                bank: "DNB".into(),
                account: Some("DNB brukskonto".into()),
                kind: kind.clone(),
            }),
        }
    );
    assert_eq!(delete(letter).await, Ok(()));
    assert!(super::placed(&ledger, letter).await.unwrap().is_none());
    assert_eq!(files(&data).len(), 1);
    ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_document_filed_by_hand_under_an_account_gone_waits_in_the_list_with_how_it_was_filed() {
    let (ledger, _data) = ledger(accounts()).await;
    let letter = placed(upload(&ledger, "brev.pdf", &bank_document()).await)
        .document
        .id;
    let kind = Kind::bank_document("2025-02-20", None);
    ledger
        .change(async |ledger| {
            super::file_by_hand(ledger, letter, "DNB", Some("Bargeld"), kind.clone()).await
        })
        .await
        .unwrap()
        .unwrap();

    // Converted again without the cash account.
    let mut without_cash = accounts();
    without_cash.remove(4);
    crate::conversion::put(&ledger, &history(without_cash))
        .await
        .unwrap();

    let placed = super::placed(&ledger, letter).await.unwrap().unwrap();
    assert_eq!(
        placed.place,
        Where::ToFile {
            read: None,
            was: Some(Filing {
                bank: "DNB".into(),
                account: Some("Bargeld".into()),
                kind,
            }),
        }
    );
    ledger.close().await.unwrap();
}

#[tokio::test]
async fn the_first_statement_waiting_with_a_number_is_its_earliest() {
    let (ledger, _data) = ledger(without_dkb()).await;
    let later = placed(upload(&ledger, "dkb.pdf", &sample("dkb-new")).await).document;
    let earlier = placed(upload(&ledger, "dkb gammel.pdf", &sample("dkb-old")).await).document;
    placed(upload(&ledger, "januar.pdf", &sample("dnb-current")).await);

    let first = super::first_waiting_like(&ledger, &later)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(first.document.id, earlier.id);
    ledger.close().await.unwrap();
}

#[tokio::test]
async fn minveos_documents_are_placed_under_its_cash_account_its_depot_or_itself() {
    // The depot's cash account, by the number the statement prints for
    // it, which the IBAN holds, as is the depot's (ADR-0013).
    let mut accounts = accounts();
    accounts.push(crate::test_app::account(
        "Minveo Depot",
        "Minveo",
        Some("1234567006"),
    ));
    let (ledger, _data) = ledger(accounts).await;
    let cash = account(&ledger, "Minveo Depot").await;
    let notice = |date: &str, document_type| Kind::bank_document(date, Some(document_type));

    let trade = placed(upload(&ledger, "Kauf.pdf", &document_sample("minveo-trade")).await);
    let statement = placed(upload(&ledger, "Vermögensübersicht.pdf", &sample("minveo")).await);
    let fee = placed(upload(&ledger, "Honorar.pdf", &document_sample("minveo-fee")).await);

    // Without the depot, its notice waits, never under the cash account
    // whose IBAN holds its number; so does the statement naming it (US-92).
    assert_eq!(
        trade.place,
        Where::ToFile {
            read: Some(ReadDocument {
                bank: "Minveo".into(),
                number: "1234567006".into(),
                kind: notice("2020-12-01", DocumentType::TransactionNotice),
            }),
            was: None,
        }
    );
    assert!(matches!(statement.place, Where::ToFile { .. }));
    assert_eq!(
        fee.place,
        Where::Filed {
            filing: Filing {
                bank: "Minveo".into(),
                account: None,
                kind: notice("2021-04-07", DocumentType::FeeStatement),
            },
            account: None,
        }
    );

    // The depot made, by its number as the statement prints it.
    let depot = ledger
        .change(async |ledger| {
            crate::account_number::make(
                ledger,
                crate::account_number::NewAccount {
                    name: "Minveo Wertpapiere",
                    depot: true,
                    cash_account: Some(cash),
                    bank: Some("Minveo"),
                    currency: "EUR",
                    number: Some("001234567006"),
                    iban: None,
                    opening: None,
                },
            )
            .await
        })
        .await
        .unwrap()
        .unwrap();
    let place_of = async |placed: &Placed| {
        super::placed(&ledger, placed.document.id)
            .await
            .unwrap()
            .unwrap()
            .place
    };
    assert_eq!(
        place_of(&trade).await,
        Where::Filed {
            filing: Filing {
                bank: "Minveo".into(),
                account: Some("Minveo Wertpapiere".into()),
                kind: notice("2020-12-01", DocumentType::TransactionNotice),
            },
            account: Some(depot),
        }
    );
    assert_eq!(
        place_of(&statement).await,
        Where::Filed {
            filing: statement_filing(),
            account: Some(cash),
        }
    );
    ledger.close().await.unwrap();
}

fn statement_filing() -> Filing {
    statement("Minveo", Some("Minveo Depot"), "2021-02-01", "2021-02-28")
}
