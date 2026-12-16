# PROTOTYPE, wipe me. Creates what Sure's API cannot: the user, an API key and
# the four accounts. Run with: docker compose exec -T web bin/rails runner - < setup.rb
family = Family.create!(name: "Prototype", currency: "NOK", country: "NO", locale: "en",
                        timezone: "Europe/Oslo", date_format: "%d.%m.%Y")
user = User.create!(family: family, email: "proto@example.com", password: "prototype1",
                    first_name: "Proto", last_name: "Type", role: "admin", onboarded_at: Time.current)
family.categories.bootstrap!
key = ApiKey.create!(user: user, name: "seed", scopes: [ "read_write" ], source: "web",
                     display_key: "proto_" + SecureRandom.hex(24))
acct = ->(name, currency, type) {
  Account.create_and_sync({ family: family, name: name, currency: currency, balance: 0,
                            accountable_type: type, accountable_attributes: {} },
                          opening_balance_date: Date.new(2021, 12, 31))
}
accounts = {
  dnb: acct.("DNB Brukskonto", "NOK", "Depository"),
  n26: acct.("N26 Girokonto", "EUR", "Depository"),
  ask: acct.("DNB Aksjesparekonto", "NOK", "Investment"),
  depot: acct.("EUR Depot", "EUR", "Investment")
}
puts({ api_key: key.display_key, accounts: accounts.transform_values(&:id),
       categories: family.categories.map { |c| [ c.name, c.id ] }.to_h }.to_json)
