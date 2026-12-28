# The bucket the invoices are kept in.
variable "region" {
  type    = string
  default = "eu-north-1"
}

resource "aws_s3_bucket" "invoices" {
  bucket = "acme-${var.region}-invoices"
  tags   = merge(local.tags, { Name = "invoices" })

  versioning {
    enabled = true
  }
}

output "names" {
  value = [for b in aws_s3_bucket.invoices[*] : upper(b.id) if b.id != null]
}
