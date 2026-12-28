# An invoice.
class Invoice < Record
  attr_reader :total

  def paid?(at: Time.now)
    total.zero? || at > 30
  end
end
