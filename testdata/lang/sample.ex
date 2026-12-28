defmodule Acme.Invoice do
  @moduledoc "An invoice."
  defstruct [:id, net: 0]

  # With tax.
  def total(%__MODULE__{net: net}, tax \\ 20) do
    net * (1 + tax / 100)
  end
end
